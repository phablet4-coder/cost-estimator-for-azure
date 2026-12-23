//! Keeps an imported Bicep file inside its own folder (task 033, audit run 1).
//!
//! The Bicep compiler reads any file the user can read through a relative path, so
//! `loadTextContent('../../secret')` would copy that file into the estimate. The check does
//! not try to tell which strings are paths, because that is easy to fool. Instead:
//!
//! - every plain string that climbs above the folder is refused, wherever it is used;
//! - every `load*` path must be a plain string, so it cannot be built from parts;
//! - the compiler reads a module of almost any extension as Bicep, so each file that could
//!   escape is checked, whatever its name (`.json` is a compiled template, not Bicep).

/// Compile-time functions that read a file.
const LOADERS: &[&str] = &["loadTextContent", "loadFileAsBase64", "loadJsonContent", "loadYamlContent", "loadDirectoryFileInfo"];

#[derive(Debug, PartialEq)]
enum Token {
    Word(String),
    /// The text of a string; `None` when it has an interpolation.
    Str(Option<String>),
    Symbol(char),
}

/// Checks one file of an imported folder. Bicep files are always checked. Another file is
/// checked when it holds something that could leave the folder if a module pointed at it.
pub fn check_file(path: &str, content: &str) -> Result<(), String> {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".json") {
        return Ok(());
    }
    let is_bicep = lower.ends_with(".bicep") || lower.ends_with(".bicepparam");
    // A path out of the folder needs "..", written out or as \u escapes, or a built load path.
    let risky = ["../", "..\\", "..'", "\\u"].iter().chain(LOADERS).any(|t| content.contains(t));
    if is_bicep || risky {
        check_source(path, content, is_bicep)?;
    }
    Ok(())
}

/// `strict` refuses text that does not lex. For other files that is normal (a shell script),
/// and the compiler cannot build a module from them either.
fn check_source(path: &str, source: &str, strict: bool) -> Result<(), String> {
    let depth = path.matches('/').count();
    let chars: Vec<char> = source.chars().collect();
    let mut tokens = Vec::new();
    let mut pos = 0;
    if lex(&chars, &mut pos, &mut tokens, false).is_err() {
        return if strict { Err(format!("{path}: a string or comment does not end. The file was not compiled.")) } else { Ok(()) };
    }

    for (i, token) in tokens.iter().enumerate() {
        match token {
            Token::Word(w) if LOADERS.contains(&w.as_str()) => {
                let rest = &tokens[i + 1..];
                let ok = match rest {
                    // The second argument of this one is a file pattern, so it is a path too.
                    [Token::Symbol('('), Token::Str(Some(_)), Token::Symbol(','), Token::Str(Some(p)), Token::Symbol(')'), ..] if w == "loadDirectoryFileInfo" => {
                        !p.contains(['/', '\\']) && !p.contains("..")
                    }
                    [Token::Symbol('('), Token::Str(Some(_)), Token::Symbol(')'), ..] => true,
                    [Token::Symbol('('), Token::Str(Some(_)), Token::Symbol(','), ..] => w != "loadDirectoryFileInfo",
                    _ => false,
                };
                if !ok {
                    return Err(format!("{path}: {w} needs a plain file path in quotes. The file was not compiled."));
                }
                if let Some(Token::Str(Some(target))) = rest.get(1) {
                    if target.contains(':') || !stays_inside(depth, target) {
                        return Err(outside(path, target));
                    }
                }
            }
            // A string with a line break is a script or a document, not a path.
            Token::Str(Some(text)) if !text.contains('\n') && has_parent_part(text) && !stays_inside(depth, text) => {
                return Err(outside(path, text));
            }
            _ => {}
        }
    }
    Ok(())
}

fn outside(path: &str, target: &str) -> String {
    format!("{path}: the path '{target}' is not a file inside the imported folder. The file was not compiled.")
}

/// True when a part of the text is "..", with or without trailing spaces (Windows drops them).
/// Not "...", which is common in descriptions.
fn has_parent_part(text: &str) -> bool {
    text.split(['/', '\\']).any(|p| p.trim_end_matches(' ') == "..")
}

/// True when `target`, read from a file `depth` folders down, never climbs above the folder.
fn stays_inside(depth: usize, target: &str) -> bool {
    if target.starts_with(['/', '\\']) || target.chars().any(char::is_control) {
        return false;
    }
    let mut level = depth;
    for part in target.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => match level.checked_sub(1) {
                Some(l) => level = l,
                None => return false,
            },
            // Windows drops trailing dots and spaces, so ".. " could mean "..".
            p if p.ends_with(['.', ' ']) => return false,
            _ => level += 1,
        }
    }
    true
}

/// Splits code into tokens, skipping comments. With `in_braces`, stops at the `}` that closes
/// the interpolation.
fn lex(c: &[char], pos: &mut usize, out: &mut Vec<Token>, in_braces: bool) -> Result<(), ()> {
    let mut open = 0usize;
    while *pos < c.len() {
        let ch = c[*pos];
        let next = c.get(*pos + 1).copied();
        if ch == '/' && next == Some('/') {
            while *pos < c.len() && !matches!(c[*pos], '\n' | '\r') {
                *pos += 1;
            }
        } else if ch == '/' && next == Some('*') {
            *pos += 2;
            while !(c.get(*pos) == Some(&'*') && c.get(*pos + 1) == Some(&'/')) {
                if *pos >= c.len() {
                    return Err(());
                }
                *pos += 1;
            }
            *pos += 2;
        } else if ch == '\'' || ch == '$' {
            let dollars = c[*pos..].iter().take_while(|&&x| x == '$').count();
            let at = *pos + dollars;
            if c.get(at) != Some(&'\'') {
                out.push(Token::Symbol(ch));
                *pos += 1;
            } else if c.get(at + 1) == Some(&'\'') && c.get(at + 2) == Some(&'\'') {
                *pos = at + 3;
                multi_line(c, pos, out, dollars)?;
            } else {
                *pos = at + 1;
                single_line(c, pos, out)?;
            }
        } else if ch.is_ascii_alphabetic() || ch == '_' {
            let start = *pos;
            while *pos < c.len() && (c[*pos].is_ascii_alphanumeric() || c[*pos] == '_') {
                *pos += 1;
            }
            out.push(Token::Word(c[start..*pos].iter().collect()));
        } else {
            if ch == '{' {
                open += 1;
            } else if ch == '}' {
                if in_braces && open == 0 {
                    *pos += 1;
                    return Ok(());
                }
                open = open.saturating_sub(1);
            }
            if !ch.is_whitespace() {
                out.push(Token::Symbol(ch));
            }
            *pos += 1;
        }
    }
    if in_braces {
        Err(())
    } else {
        Ok(())
    }
}

/// The rest of a `'...'` string. Code inside `${}` is lexed too, so a call hidden there is seen.
fn single_line(c: &[char], pos: &mut usize, out: &mut Vec<Token>) -> Result<(), ()> {
    let mut text = String::new();
    let mut code = Vec::new();
    let mut plain = true;
    loop {
        match *c.get(*pos).ok_or(())? {
            '\'' => {
                *pos += 1;
                break;
            }
            '\n' | '\r' => return Err(()),
            '\\' => {
                *pos += 1;
                let e = *c.get(*pos).ok_or(())?;
                *pos += 1;
                text.push(match e {
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    'u' if c.get(*pos) == Some(&'{') => {
                        let end = *pos + c[*pos..].iter().position(|&x| x == '}').ok_or(())?;
                        let hex: String = c[*pos + 1..end].iter().collect();
                        *pos = end + 1;
                        // The compiler takes any value up to 10FFFF, surrogates too, so this must.
                        let code = u32::from_str_radix(&hex, 16).ok().filter(|&n| n <= 0x10FFFF).ok_or(())?;
                        char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER)
                    }
                    other => other,
                });
            }
            '$' if c.get(*pos + 1) == Some(&'{') => {
                plain = false;
                *pos += 2;
                lex(c, pos, &mut code, true)?;
            }
            other => {
                text.push(other);
                *pos += 1;
            }
        }
    }
    out.push(Token::Str(plain.then_some(text)));
    out.append(&mut code);
    Ok(())
}

/// The rest of a `'''...'''` string; with `dollars` > 0, that many `$` and a `{` start code.
fn multi_line(c: &[char], pos: &mut usize, out: &mut Vec<Token>, dollars: usize) -> Result<(), ()> {
    let mut text = String::new();
    let mut code = Vec::new();
    let mut plain = true;
    // A newline right after the opening quotes is not part of the string.
    if c.get(*pos) == Some(&'\r') {
        *pos += 1;
    }
    if c.get(*pos) == Some(&'\n') {
        *pos += 1;
    }
    loop {
        let ch = *c.get(*pos).ok_or(())?;
        if ch == '\'' && c.get(*pos + 1) == Some(&'\'') && c.get(*pos + 2) == Some(&'\'') {
            *pos += 3;
            while c.get(*pos) == Some(&'\'') {
                text.push('\'');
                *pos += 1;
            }
            break;
        }
        if ch == '$' && dollars > 0 {
            let run = c[*pos..].iter().take_while(|&&x| x == '$').count();
            if run >= dollars && c.get(*pos + run) == Some(&'{') {
                plain = false;
                *pos += run + 1;
                lex(c, pos, &mut code, true)?;
                continue;
            }
        }
        text.push(ch);
        *pos += 1;
    }
    out.push(Token::Str(plain.then_some(text)));
    out.append(&mut code);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::check_file;

    #[test]
    fn paths_that_leave_the_folder_are_refused() {
        for bad in [
            "var a = loadTextContent('../secret')",
            "var a = loadFileAsBase64('a/../../secret')",
            "var a = sys.loadJsonContent('..\\\\secret.json')",
            "var a = loadYamlContent('\\u{2e}\\u{2e}/secret')",
            "var a = loadTextContent /* c */ (\n  '../secret', 'utf-8')",
            "var a = 'x ${loadTextContent('../secret')} y'",
            "var a = $'''\n${loadTextContent('../secret')}'''",
            "var a = loadDirectoryFileInfo('..')",
            "var a = loadDirectoryFileInfo('sub', '../../etc/*')",
            "var p = '*'\nvar a = loadDirectoryFileInfo('sub', p)",
            "var a = loadTextContent('/etc/passwd')",
            "var a = loadTextContent('C:/x')",
            "var a = loadTextContent('.. /x')",
            "var p = 'secret'\nvar a = loadTextContent(p)",
            "var a = loadTextContent('.' + './secret')",
            "var a = loadTextContent('${x}./secret')",
            "import {loadTextContent as r} from 'sys'",
            "module m '../x.bicep' = {}",
            "module m 'br/../../secret.bicep' = {}",
            "module m 'ts/../../secret.json' = {}",
            "import * as resource from '../x.bicep'",
            "import {a} from '../x.bicep'",
            "using '../../main.bicep'",
            "param n = {resource: 'a'}.resource\n/**/using '../victim.bicep'",
            "using './main.bicep'\nparam n = {resource: 'a'}.resource\nextends '../v.bicepparam'",
            "var a = 'open",
        ] {
            assert!(check_file("main.bicep", bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn paths_inside_the_folder_and_plain_text_are_accepted() {
        for good in [
            "var a = loadTextContent('../cloud-init/app.yaml')",
            "var a = loadFileAsBase64('./x.sh')",
            "var a = loadDirectoryFileInfo('../scripts', '*.sh')",
            "module m '../modules/x.bicep' = {}",
            "module m 'br/public:avm/res/network/virtual-network:0.5.0' = {}",
            "import * as s from 'sys'\nimport {t} from '../types.bicep'",
            "resource from 'Microsoft.Storage/storageAccounts@2023-01-01' existing = {name: 'abc'}",
            "// loadTextContent('../x')\n/* module m '../../y' */",
            "@description('e.g. /subscriptions/.../resourceGroups/rg')\nvar e = '...'",
            "var cmd = 'cd .. && ls'\nvar m = '''\nloadTextContent('../../x')\ncd ../..\n'''",
        ] {
            assert_eq!(check_file("sub/main.bicep", good), Ok(()), "{good}");
        }
    }

    #[test]
    fn a_module_with_another_extension_is_checked_too() {
        for name in ["x.txt", "x.sh", "x.yaml", "x.conf"] {
            assert!(check_file(name, "output o string = loadTextContent('../secret')").is_err(), "{name}");
        }
        let surrogate = "output o string = loadTextContent('../secret')\nvar s = '\\u{D800}'";
        assert!(check_file("x.txt", surrogate).is_err());
        // Real scripts and compiled templates pass.
        assert_eq!(check_file("x.sh", "#!/bin/sh\n# don't stop\ncd ../tmp\n"), Ok(()));
        assert_eq!(check_file("x.json", "{\"a\": \"../../x\"}"), Ok(()));
    }
}
