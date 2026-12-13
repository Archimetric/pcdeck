//! 내부 설계 문서를 읽는 시험 도우미 (원장 R-044 ⓒ).
//!
//! 공개용으로 내보낸 소스 트리에는 내부 설계 문서 폴더(`docs/plan`)와 그 밖의 `docs/` 아래 문서가 없다. 설계 문서를 코드와
//! 대조하는 시험은 그 트리에서 "파일 없음" 으로 실패하면 안 되므로, **`docs/plan` 폴더가 통째로 없을 때만** 대조를 건너뛴다.
//! 개발 트리에는 `docs/plan` 이 있으므로 거기서는 문서 하나가 없거나 읽히지 않으면 지금처럼 패닉이다(조용히 건너뛰는 일이 없다 —
//! 건너뜀의 판정 기준은 `docs/plan` 폴더 하나뿐이다).
//!
//! 이 파일 하나를 모든 시험 묶음이 끼워 쓴다(사본을 두지 않는다) — 코어 통합 시험은 `#[path = "common/design_docs.rs"] mod design_docs;`,
//! 앱·설치기 단위 시험은 각 `main.rs` 에서 `#[cfg(test)] #[path = "../../pcdeck-core/tests/common/design_docs.rs"] mod design_docs;`.
//! 저장소 루트는 끼워 넣은 크레이트의 `CARGO_MANIFEST_DIR`(`crates/<이름>`)에서 두 단계 위다.

#![allow(dead_code)]

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// 저장소 루트(이 파일을 끼워 넣는 크레이트는 모두 `crates/<이름>` 깊이).
pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// 내부 설계 문서 `rel`(저장소 루트 기준, 예 `docs/plan/03-features.md`)을 읽는다.
/// - `docs/plan` 폴더가 통째로 없으면(공개 소스 트리) `None` — 부르는 시험은 그대로 끝낸다(건너뜀 한 줄을 stderr 에 남긴다).
/// - `docs/plan` 이 있으면(개발 트리) 반드시 읽혀야 한다 — 못 읽으면 패닉.
pub fn read(rel: &str) -> Option<String> {
    read_from(&repo_root(), rel)
}

/// [`read`] 의 루트를 받는 꼴(도우미 자체 시험이 임시 폴더로 두 경우를 가른다).
pub fn read_from(root: &Path, rel: &str) -> Option<String> {
    let plan = root.join("docs").join("plan");
    match std::fs::metadata(&plan) {
        Ok(_) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {
            eprintln!("design_docs: skipped (no docs/plan folder in this source tree) — {rel}");
            return None;
        }
        Err(e) => panic!("design_docs: cannot inspect {}: {e}", plan.display()),
    }
    match std::fs::read_to_string(root.join(rel)) {
        Ok(text) => Some(text),
        Err(e) => panic!("design_docs: docs/plan exists but {rel} cannot be read: {e}"),
    }
}
