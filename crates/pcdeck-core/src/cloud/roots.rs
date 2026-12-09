//! 동기화 루트 목록 → `cloud_roots` (IF-05 `list_roots`, F-03.13, MASTERPLAN-R3 D-11).
//!
//! - 원천([`SyncRootSource`])을 한 번 읽어 현재 사용자의 루트를 `cloud_roots` 에 넣거나 고친다(`visible=1`,
//!   `last_seen_at_ms`). 이번에 보이지 않은 루트는 지우지 않고 `visible=0`(03 §4.2 — 사용자가 지울 때까지 보존).
//! - 키는 있는데 이 사용자 경로 값을 못 읽은 루트(`unreadable`)는 숨기지 않는다(읽기 오류를 "사라짐" 으로 오인하지 않음).
//! - 원천 자체를 못 읽으면 `ENUM_FAILED` — DB 는 건드리지 않고 `capability_probe`(warn) 를 남긴다. 호출자(T4)는 그때
//!   클라우드 화면을 숨긴다(IF-05). 고정 상태를 남기지 않으므로 다음 읽기가 성공하면 그대로 돌아온다(래치 없음).
//! - 제공자 키는 ID 의 제공자 칸으로 정한다. `OneDrive` 만 문서 예시(`OneDrive!S-1-1234!Personal`)와 S-10 실측 근거가
//!   있고, 나머지 대응(Dropbox·Google Drive·iCloud·Box·Nextcloud)은 **표시용 추정**이다 — 신뢰는 어차피 `experimental`.
//! - 실행 파일 이름은 레지스트리에 없다(S-10 8행) → 제공자별 대응. OneDrive 만 `OneDrive.exe`(R0 S-4 관측, 모드의
//!   `CLOUD_CLIENTS` 와 같은 원천), 나머지는 모름(`NULL`).

use super::CloudError;
use super::record;
use super::registry::{SyncRootRead, SyncRootSource};
use super::trust::trust_of;
use crate::storage::fsops::verbatim_path;
use crate::storage::types::CloudTrust;
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::path::{Path, PathBuf};

/// `cloud_roots.provider_key` (03 DDL 주석의 값).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderKey {
    OneDrive,
    Dropbox,
    GDrive,
    ICloud,
    Box,
    Nextcloud,
    Other,
}

impl ProviderKey {
    pub const ALL: [ProviderKey; 7] = [
        ProviderKey::OneDrive,
        ProviderKey::Dropbox,
        ProviderKey::GDrive,
        ProviderKey::ICloud,
        ProviderKey::Box,
        ProviderKey::Nextcloud,
        ProviderKey::Other,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            ProviderKey::OneDrive => "onedrive",
            ProviderKey::Dropbox => "dropbox",
            ProviderKey::GDrive => "gdrive",
            ProviderKey::ICloud => "icloud",
            ProviderKey::Box => "box",
            ProviderKey::Nextcloud => "nextcloud",
            ProviderKey::Other => "other",
        }
    }

    pub fn parse(s: &str) -> Option<ProviderKey> {
        ProviderKey::ALL.into_iter().find(|k| k.as_str() == s)
    }

    /// 루트 경로에서 이름을 못 얻을 때의 표시 이름.
    pub fn label(self) -> &'static str {
        match self {
            ProviderKey::OneDrive => "OneDrive",
            ProviderKey::Dropbox => "Dropbox",
            ProviderKey::GDrive => "Google Drive",
            ProviderKey::ICloud => "iCloud",
            ProviderKey::Box => "Box",
            ProviderKey::Nextcloud => "Nextcloud",
            ProviderKey::Other => crate::i18n::table::resp_storage::CLOUD_PROVIDER_OTHER.now(),
        }
    }

    /// 동기화 앱 실행 파일 이름(프로세스 확인용). 근거 있는 것은 OneDrive 하나.
    pub fn client_exe_name(self) -> Option<&'static str> {
        match self {
            ProviderKey::OneDrive => crate::modes::os::cloud_spec("OneDrive.exe").map(|c| c.exe_name),
            _ => None,
        }
    }

    fn from_provider_field(p: &str) -> ProviderKey {
        if p.eq_ignore_ascii_case("OneDrive") {
            return ProviderKey::OneDrive;
        }
        let lower = p.to_ascii_lowercase();
        if lower.starts_with("dropbox") {
            ProviderKey::Dropbox
        } else if lower.contains("googledrive") || lower.starts_with("drivefs") {
            ProviderKey::GDrive
        } else if lower.starts_with("icloud") {
            ProviderKey::ICloud
        } else if lower.starts_with("box") {
            ProviderKey::Box
        } else if lower.starts_with("nextcloud") {
            ProviderKey::Nextcloud
        } else {
            ProviderKey::Other
        }
    }
}

/// 동기화 루트 ID `[제공자]![Windows SID]![계정]` (문서 `StorageProviderSyncRootInfo.Id`) 를 칸으로 나눈 것.
/// 칸이 모자라면 없는 칸은 `None`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncRootId {
    pub raw: String,
    pub provider: String,
    pub sid: Option<String>,
    pub account: Option<String>,
}

impl SyncRootId {
    pub fn parse(raw: &str) -> SyncRootId {
        let mut parts = raw.splitn(3, '!');
        let provider = parts.next().unwrap_or("").to_owned();
        let sid = parts.next().map(str::to_owned);
        let account = parts.next().filter(|a| !a.is_empty()).map(str::to_owned);
        SyncRootId { raw: raw.to_owned(), provider, sid, account }
    }

    pub fn provider_key(&self) -> ProviderKey {
        ProviderKey::from_provider_field(&self.provider)
    }
}

/// `cloud_roots` 한 행.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RootRow {
    pub id: i64,
    pub provider_key: String,
    pub display_name: String,
    pub root_path: PathBuf,
    pub sync_root_id: String,
    pub client_exe_name: Option<String>,
    pub trust_level: CloudTrust,
    pub visible: bool,
    pub detected_at_ms: i64,
    pub last_seen_at_ms: i64,
}

impl RootRow {
    pub fn is_verified(&self) -> bool {
        self.trust_level == CloudTrust::Verified
    }

    fn from_row(r: &Row<'_>) -> rusqlite::Result<RootRow> {
        let trust: String = r.get(6)?;
        let path: String = r.get(3)?;
        Ok(RootRow {
            id: r.get(0)?,
            provider_key: r.get(1)?,
            display_name: r.get(2)?,
            root_path: PathBuf::from(path),
            sync_root_id: r.get(4)?,
            client_exe_name: r.get(5)?,
            // 손으로 고친 DB 의 모르는 값 = 보수 쪽(실험적)
            trust_level: CloudTrust::parse(&trust).unwrap_or(CloudTrust::Experimental),
            visible: r.get::<_, i64>(7)? == 1,
            detected_at_ms: r.get(8)?,
            last_seen_at_ms: r.get(9)?,
        })
    }
}

const COLUMNS: &str = "id, provider_key, display_name, root_path, sync_root_id, client_exe_name, trust_level, visible, \
                       detected_at_ms, last_seen_at_ms";

/// 한 번 읽기의 결과.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RefreshOutcome {
    /// 지금 보이는 루트(`visible=1`), id 순.
    pub visible: Vec<RootRow>,
    /// 이번에 새로 숨긴 행 수(사라진 루트).
    pub hidden_now: usize,
    /// 경로 값을 못 읽어 그대로 둔 루트 수.
    pub unreadable: usize,
    /// 경로 모양이 받을 수 없는 꼴(UNC·상대·UTF-16 아님 등)이라 무시한 루트 수.
    pub ignored: usize,
}

/// 표시 이름 = 루트 폴더 이름(탐색기에 보이는 이름), 없으면 제공자 이름.
fn display_name_of(path: &Path, key: ProviderKey) -> String {
    path.file_name().and_then(|n| n.to_str()).filter(|n| !n.is_empty()).map_or_else(|| key.label().to_owned(), str::to_owned)
}

/// 원천을 읽어 `cloud_roots` 를 맞춘다. 실패하면 DB 를 건드리지 않고 `capability_probe` 를 남긴 뒤 `ENUM_FAILED`.
pub fn refresh(conn: &Connection, source: &dyn SyncRootSource, now_ms: i64) -> Result<RefreshOutcome, CloudError> {
    let read = match source.read() {
        Ok(r) => r,
        Err(e) => {
            record::capability(conn, "cloud_enum", "error", Some(e.code), now_ms);
            return Err(CloudError::EnumFailed(e.code));
        }
    };
    apply_read(conn, &read, now_ms)
}

fn apply_read(conn: &Connection, read: &SyncRootRead, now_ms: i64) -> Result<RefreshOutcome, CloudError> {
    let tx = conn.unchecked_transaction()?;
    let mut seen: Vec<i64> = Vec::new();
    let mut ignored = 0usize;
    for root in &read.roots {
        // 드라이브 문자 절대 경로만(UNC·장치·상대·`..` 거부 — 온라인 전용은 로컬 디스크 공간 문제다)
        let Some(path_text) = root.root_path.to_str() else {
            ignored += 1;
            continue;
        };
        if path_text.starts_with(r"\\") || verbatim_path(&root.root_path).is_err() {
            ignored += 1;
            continue;
        }
        let id = SyncRootId::parse(&root.sync_root_id);
        let key = id.provider_key();
        let trust = trust_of(&id);
        let display = display_name_of(&root.root_path, key);
        let exe = key.client_exe_name();
        let existing: Option<i64> = tx
            .query_row("SELECT id FROM cloud_roots WHERE root_path = ?1", params![path_text], |r| r.get(0))
            .optional()?;
        let row_id = match existing {
            Some(rid) => {
                tx.execute(
                    "UPDATE cloud_roots SET provider_key = ?2, display_name = ?3, sync_root_id = ?4, client_exe_name = ?5, \
                     trust_level = ?6, visible = 1, last_seen_at_ms = ?7 WHERE id = ?1",
                    params![rid, key.as_str(), display, root.sync_root_id, exe, trust.as_str(), now_ms],
                )?;
                rid
            }
            None => {
                tx.execute(
                    "INSERT INTO cloud_roots (provider_key, display_name, root_path, sync_root_id, client_exe_name, \
                     trust_level, visible, detected_at_ms, last_seen_at_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7, ?7)",
                    params![key.as_str(), display, path_text, root.sync_root_id, exe, trust.as_str(), now_ms],
                )?;
                tx.last_insert_rowid()
            }
        };
        if !seen.contains(&row_id) {
            seen.push(row_id);
        }
    }
    // 이번에 안 보인 행을 숨긴다 — 단 경로를 못 읽은 루트(같은 sync_root_id)는 그대로.
    let mut hidden_now = 0usize;
    {
        let mut stmt = tx.prepare("SELECT id, sync_root_id FROM cloud_roots WHERE visible = 1")?;
        let rows: Vec<(i64, String)> =
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        for (rid, sync_id) in rows {
            if seen.contains(&rid) || read.unreadable.iter().any(|u| u == &sync_id) {
                continue;
            }
            hidden_now += tx.execute("UPDATE cloud_roots SET visible = 0 WHERE id = ?1", params![rid])?;
        }
    }
    tx.commit()?;
    Ok(RefreshOutcome { visible: list_visible(conn)?, hidden_now, unreadable: read.unreadable.len(), ignored })
}

/// 지금 보이는 루트(`visible=1`), id 순. 0개면 화면은 클라우드 카드를 만들지 않는다(F-03.13, AC-17).
pub fn list_visible(conn: &Connection) -> Result<Vec<RootRow>, CloudError> {
    let mut stmt = conn.prepare(&format!("SELECT {COLUMNS} FROM cloud_roots WHERE visible = 1 ORDER BY id"))?;
    let rows = stmt.query_map([], RootRow::from_row)?.collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// id 로 한 행(보이지 않는 행 포함).
pub fn get(conn: &Connection, id: i64) -> Result<Option<RootRow>, CloudError> {
    Ok(conn.query_row(&format!("SELECT {COLUMNS} FROM cloud_roots WHERE id = ?1"), params![id], RootRow::from_row).optional()?)
}

/// 동작에 쓸 루트 — 없거나 `visible=0` 이면 `ROOT_NOT_FOUND`.
pub fn get_visible(conn: &Connection, id: i64) -> Result<RootRow, CloudError> {
    match get(conn, id)? {
        Some(r) if r.visible => Ok(r),
        _ => Err(CloudError::RootNotFound),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id_parsing() {
        let id = SyncRootId::parse("OneDrive!S-1-5-21-1!Personal|x!y");
        assert_eq!(id.provider, "OneDrive");
        assert_eq!(id.sid.as_deref(), Some("S-1-5-21-1"));
        assert_eq!(id.account.as_deref(), Some("Personal|x!y"), "세 번째 칸은 나머지 전부");
        let short = SyncRootId::parse("Something");
        assert_eq!((short.sid, short.account), (None, None));
    }

    #[test]
    fn provider_keys() {
        let k = |s: &str| SyncRootId::parse(s).provider_key();
        assert_eq!(k("OneDrive!S!Personal"), ProviderKey::OneDrive);
        assert_eq!(k("onedrive!S!Personal"), ProviderKey::OneDrive);
        assert_eq!(k("Dropbox!S!1"), ProviderKey::Dropbox);
        assert_eq!(k("GoogleDrive!S!a"), ProviderKey::GDrive);
        assert_eq!(k("DriveFS!S!a"), ProviderKey::GDrive);
        assert_eq!(k("iCloudDrive!S!a"), ProviderKey::ICloud);
        assert_eq!(k("Box!S!a"), ProviderKey::Box);
        assert_eq!(k("Nextcloud!S!a"), ProviderKey::Nextcloud);
        assert_eq!(k("ContosoSync!S!a"), ProviderKey::Other);
        for key in ProviderKey::ALL {
            assert_eq!(ProviderKey::parse(key.as_str()), Some(key));
        }
        assert_eq!(ProviderKey::OneDrive.client_exe_name(), Some("OneDrive.exe"));
        assert_eq!(ProviderKey::Dropbox.client_exe_name(), None, "근거 없는 실행 파일 이름은 두지 않는다");
    }

    #[test]
    fn display_names() {
        assert_eq!(display_name_of(Path::new(r"C:\Users\a\OneDrive"), ProviderKey::OneDrive), "OneDrive");
        assert_eq!(display_name_of(Path::new(r"C:\Users\a\OneDrive - 회사"), ProviderKey::OneDrive), "OneDrive - 회사");
        assert_eq!(display_name_of(Path::new(r"D:\"), ProviderKey::Dropbox), "Dropbox");
    }
}
