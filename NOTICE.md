# Notices

## This project

Copyright (c) 2026 Thomas Ross. The original source code and documents have the MIT License. Read [LICENSE](./LICENSE).

This project is independent. It has no connection with Microsoft or with the other organizations in this file. They do not approve or sponsor it. The names are used only to identify their products. The MIT License gives no rights to these trademarks.

## Trademarks

- Microsoft, Azure, Bicep, Windows, Visual Studio and TypeScript are trademarks of the Microsoft group of companies.
- Anthropic and Claude are trademarks of Anthropic, PBC.
- OpenAI and ChatGPT are trademarks of OpenAI.
- Google and Gemini are trademarks of Google LLC.
- Ollama and LM Studio are the names of products of their owners.
- Rust and Cargo are trademarks of the Rust Foundation.
- Tauri is a trademark of the Tauri Programme within the Commons Conservancy.
- React is a trademark of Meta Platforms, Inc.
- Node.js is a trademark of the OpenJS Foundation.
- Docker is a trademark of Docker, Inc.
- Git is a trademark of Software Freedom Conservancy. GitHub is a trademark of GitHub, Inc.
- Tabler is the name of a project of its authors.
- ASD-STE100 Simplified Technical English is a registered European Union trademark (No. 017966390) and the copyright of the Aerospace, Security and Defence Industries Association of Europe (ASD).

All other trademarks are the property of their owners.

The documents of this project use the ASD-STE100 writing style. This is not a certification, and ASD does not endorse these documents. This repository does not include the ASD-STE100 specification or its dictionary.

## Price data

The test files in `crates/azprice-core/tests/fixtures` contain data from the Azure Retail Prices API. This data belongs to Microsoft. The MIT License does not apply to it. The prices can be out of date.

## Azure architecture icons

The files in `apps/azure-pricing/src/assets/azure-icons` are icons of Microsoft, from the Azure architecture icons (V25): https://learn.microsoft.com/azure/architecture/icons/

The MIT License does not apply to these files. Microsoft permits their use in architecture diagrams, training materials and documentation, and reserves all other rights. Do not crop, flip, rotate or distort an icon.

## Third-party software

| Component | License |
| --- | --- |
| Tabler 1.7.3 (files in `apps/azure-pricing/public/assets`) | MIT |
| IBM Plex Sans and JetBrains Mono fonts | SIL Open Font License 1.1 |
| Lucide icons | ISC |
| React | MIT |
| Tauri | MIT or Apache-2.0 |
| Azure Verified Modules (the generated Bicep files refer to them) | MIT |

The Rust and npm dependencies have their own licenses. Most are MIT, Apache-2.0, BSD, ISC, Zlib or Unicode-3.0. The Tauri application also uses some unchanged crates with the Mozilla Public License 2.0 (`cssparser`, `cssparser-macros`, `dtoa-short`, `option-ext` and `selectors`). You can get their source code from https://crates.io.

If you give an installer to other people, include the license texts of the dependencies.

## Tabler license

```text
MIT License

Copyright (c) 2018-2026 The Tabler Authors
Copyright (c) 2018-2026 codecalm.net Paweł Kuna

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
