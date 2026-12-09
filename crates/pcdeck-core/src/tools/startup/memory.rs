//! 시작 프로그램 메모리 칸 (R13 T-C, SPEC-R13 D-12 · 03 F-37.1 · AC-101).
//!
//! **값의 원본 = 메모리 표시와 같은 수집기 표본**: 앱이 대시보드 `processes.top`(홈 "상위 프로그램")에 주는 것과 같은 [`ProcessSnapshot`]
//! (실행 파일 이름 — 대소문자 무시 — 별 묶음, `PrivateUsage` = 커밋 차지 합계)을 그대로 받는다. 여기서는 프로세스 메모리를 새로 읽지 않는다.
//! 그래서 표시 값은 같은 시각의 메모리 표시 묶음 값과 같다(AC-101 "같은 프로세스 묶음 기준").
//!
//! **그 묶음이 이 시작 항목인지**는 경로로 확인한다 — 시작 항목의 실행 파일 경로(명령줄을 `ExpandEnvironmentStringsW` 로 펼쳐 찾은 것,
//! `enumerate.rs`)와 지금 도는 같은 이름 프로세스들의 이미지 경로(`QueryFullProcessImageNameW`)를 견준다:
//! ① 고정 드라이브 경로면 짧은 이름(8.3)을 `GetLongPathNameW` 로 펼친다(못 펼치면 그대로) ② `/` → `\` ③ 대소문자 무시(Windows 파일 이름
//! 규칙). 같은 경로가 하나라도 있으면 그 이름 묶음의 커밋 합계, 없으면(돌고 있지 않음·다른 폴더의 같은 이름·열 수 없음) `None` — 화면은
//! "—" 이다(0 이 아니다 — 값을 지어내지 않는다). 묶음 커밋을 읽지 못했어도 `None`.

use super::backend::StartupBackend;
use super::model::{Locality, locality};
use crate::model::ProcessSnapshot;

fn file_name(path: &str) -> Option<&str> {
    path.trim().trim_matches('"').rsplit(['\\', '/']).next().filter(|f| !f.is_empty())
}

/// 경로 비교용 모양(위 ①~③).
fn normalize<B: StartupBackend + ?Sized>(b: &B, path: &str) -> String {
    let long = match locality(path, |r| b.drive_kind(r)) {
        Locality::Fixed(p) => b.long_path(&p).unwrap_or(p),
        _ => path.trim().trim_matches('"').to_owned(),
    };
    long.replace('/', "\\").to_lowercase()
}

/// 한 시작 항목의 메모리(커밋 바이트). `program` = 그 항목의 실행 파일 경로(없으면 `None`).
pub fn entry_memory<B: StartupBackend + ?Sized>(b: &B, program: Option<&str>, procs: &ProcessSnapshot) -> Option<i64> {
    let program = program?;
    let file = file_name(program)?;
    // 표본에 그 이름 묶음이 없으면 돌고 있지 않다 — 이미지 경로를 열어 보지도 않는다
    let commit = procs.groups.iter().find(|g| g.exe_name.eq_ignore_ascii_case(file))?.commit_bytes?;
    let want = normalize(b, program);
    b.running_image_paths(file).iter().any(|p| normalize(b, p) == want).then_some(commit)
}
