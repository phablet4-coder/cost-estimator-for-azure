//! Local SQLite: saved estimates, saved Bicep builds and the price cache. One file in the app's own data folder.

use crate::model::Estimate;
use crate::price::{parse_rows, PriceRow};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub struct Store {
    conn: Connection,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EstimateSummary {
    pub id: String,
    pub name: String,
    pub description: String,
    pub resource_count: usize,
    pub updated_at: String,
    /// Last priced monthly total, as text, if the app stored one.
    pub last_total: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CacheInfo {
    pub entries: i64,
    pub rows: i64,
    pub oldest_epoch: Option<i64>,
    pub newest_epoch: Option<i64>,
}

/// One saved Bicep build without its body. The body (files, answers, cost snapshot, findings) is
/// JSON owned by the `azprice-bicep` crate; the store keeps it as text.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BicepBuildMeta {
    pub id: String,
    pub name: String,
    pub estimate_id: String,
    pub fingerprint: String,
    /// "auto" or "guided".
    pub mode: String,
    pub created_at: String,
    pub updated_at: String,
    /// Monthly total when the build was made, as text.
    pub total: String,
    /// "Draft", "Validated" or "Failed".
    pub status: String,
}

fn e(err: rusqlite::Error) -> String {
    err.to_string()
}

impl Store {
    pub fn open(path: &Path) -> Result<Store, String> {
        Self::init(Connection::open(path).map_err(e)?)
    }

    pub fn open_in_memory() -> Result<Store, String> {
        Self::init(Connection::open_in_memory().map_err(e)?)
    }

    fn init(conn: Connection) -> Result<Store, String> {
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE IF NOT EXISTS estimates (
               id TEXT PRIMARY KEY, name TEXT NOT NULL, updated_at TEXT NOT NULL,
               last_total TEXT NOT NULL DEFAULT '', body TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS price_cache (
               filter TEXT PRIMARY KEY, fetched_epoch INTEGER NOT NULL,
               row_count INTEGER NOT NULL, rows_json TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS bicep_builds (
               id TEXT PRIMARY KEY, name TEXT NOT NULL, estimate_id TEXT NOT NULL,
               fingerprint TEXT NOT NULL, mode TEXT NOT NULL, created_at TEXT NOT NULL,
               updated_at TEXT NOT NULL, total TEXT NOT NULL, status TEXT NOT NULL, body TEXT NOT NULL);",
        )
        .map_err(e)?;
        Ok(Store { conn })
    }

    // -- estimates ------------------------------------------------------------------------------

    pub fn save_estimate(&self, est: &Estimate, last_total: &str) -> Result<(), String> {
        let body = serde_json::to_string(est).map_err(|x| x.to_string())?;
        self.conn
            .execute(
                "INSERT INTO estimates (id, name, updated_at, last_total, body) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(id) DO UPDATE SET name=?2, updated_at=?3, last_total=?4, body=?5",
                params![est.id, est.name, est.updated_at, last_total, body],
            )
            .map_err(e)?;
        Ok(())
    }

    pub fn get_estimate(&self, id: &str) -> Result<Option<Estimate>, String> {
        let body: Option<String> = self
            .conn
            .query_row("SELECT body FROM estimates WHERE id = ?1", params![id], |r| r.get(0))
            .optional()
            .map_err(e)?;
        body.map(|b| serde_json::from_str(&b).map_err(|x| x.to_string())).transpose()
    }

    pub fn list_estimates(&self) -> Result<Vec<EstimateSummary>, String> {
        let mut st = self
            .conn
            .prepare("SELECT body, updated_at, last_total FROM estimates ORDER BY updated_at DESC")
            .map_err(e)?;
        let rows = st
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))
            .map_err(e)?;
        let mut out = Vec::new();
        for row in rows {
            let (body, updated_at, last_total) = row.map_err(e)?;
            let est: Estimate = serde_json::from_str(&body).map_err(|x| x.to_string())?;
            out.push(EstimateSummary {
                id: est.id,
                name: est.name,
                description: est.description,
                resource_count: est.resources.len(),
                updated_at,
                last_total,
            });
        }
        Ok(out)
    }

    pub fn delete_estimate(&self, id: &str) -> Result<bool, String> {
        Ok(self.conn.execute("DELETE FROM estimates WHERE id = ?1", params![id]).map_err(e)? > 0)
    }

    // -- Bicep builds ---------------------------------------------------------------------------

    pub fn save_bicep_build(&self, m: &BicepBuildMeta, body: &str) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO bicep_builds (id, name, estimate_id, fingerprint, mode, created_at, updated_at, total, status, body)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(id) DO UPDATE SET name=?2, estimate_id=?3, fingerprint=?4, mode=?5,
                   updated_at=?7, total=?8, status=?9, body=?10",
                params![m.id, m.name, m.estimate_id, m.fingerprint, m.mode, m.created_at, m.updated_at, m.total, m.status, body],
            )
            .map_err(e)?;
        Ok(())
    }

    const BUILD_COLS: &'static str = "id, name, estimate_id, fingerprint, mode, created_at, updated_at, total, status";

    fn build_meta(r: &rusqlite::Row) -> rusqlite::Result<BicepBuildMeta> {
        Ok(BicepBuildMeta {
            id: r.get(0)?,
            name: r.get(1)?,
            estimate_id: r.get(2)?,
            fingerprint: r.get(3)?,
            mode: r.get(4)?,
            created_at: r.get(5)?,
            updated_at: r.get(6)?,
            total: r.get(7)?,
            status: r.get(8)?,
        })
    }

    /// The build's metadata and its JSON body.
    pub fn get_bicep_build(&self, id: &str) -> Result<Option<(BicepBuildMeta, String)>, String> {
        self.conn
            .query_row(&format!("SELECT {}, body FROM bicep_builds WHERE id = ?1", Self::BUILD_COLS), params![id], |r| {
                Ok((Self::build_meta(r)?, r.get(9)?))
            })
            .optional()
            .map_err(e)
    }

    /// Newest first.
    pub fn list_bicep_builds(&self) -> Result<Vec<BicepBuildMeta>, String> {
        let mut st = self
            .conn
            .prepare(&format!("SELECT {} FROM bicep_builds ORDER BY updated_at DESC, id", Self::BUILD_COLS))
            .map_err(e)?;
        let rows = st.query_map([], Self::build_meta).map_err(e)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(e)
    }

    pub fn delete_bicep_build(&self, id: &str) -> Result<bool, String> {
        Ok(self.conn.execute("DELETE FROM bicep_builds WHERE id = ?1", params![id]).map_err(e)? > 0)
    }

    // -- price cache ----------------------------------------------------------------------------

    pub fn cache_get(&self, filter: &str) -> Result<Option<(i64, Vec<PriceRow>)>, String> {
        let hit: Option<(i64, String)> = self
            .conn
            .query_row("SELECT fetched_epoch, rows_json FROM price_cache WHERE filter = ?1", params![filter], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()
            .map_err(e)?;
        match hit {
            Some((t, json)) => Ok(Some((t, parse_rows(&json)?))),
            None => Ok(None),
        }
    }

    /// Store the API's raw rows for a filter. `rows_json` is a JSON array of API items.
    pub fn cache_put(&self, filter: &str, epoch: i64, rows_json: &str, row_count: usize) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO price_cache (filter, fetched_epoch, row_count, rows_json) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(filter) DO UPDATE SET fetched_epoch=?2, row_count=?3, rows_json=?4",
                params![filter, epoch, row_count as i64, rows_json],
            )
            .map_err(e)?;
        Ok(())
    }

    pub fn cache_info(&self) -> Result<CacheInfo, String> {
        self.conn
            .query_row(
                "SELECT COUNT(*), COALESCE(SUM(row_count),0), MIN(fetched_epoch), MAX(fetched_epoch) FROM price_cache",
                [],
                |r| Ok(CacheInfo { entries: r.get(0)?, rows: r.get(1)?, oldest_epoch: r.get(2)?, newest_epoch: r.get(3)? }),
            )
            .map_err(e)
    }

    pub fn cache_clear(&self) -> Result<(), String> {
        self.conn.execute("DELETE FROM price_cache", []).map_err(e)?;
        Ok(())
    }
}
