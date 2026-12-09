//! 실패 기록 `%TEMP%\pcdeck-setup-<시각>.log` (SPEC-R6 §2.1 종료 코드 2). **경로·사용자 이름 없이** — 줄에는 단계 이름·결과 이름·
//! Win32 오류 번호·버전만 넣는다(부르는 쪽 규칙: `line` 에 경로를 넘기지 않는다. 시험 `no_path_like_text` 가 모양을 확인).
//! 운영은 실패(종료 코드 2)일 때만 파일로 남기고, 시험 기능 빌드의 시험 위치는 늘 `<시험 폴더>\logs` 에 남긴다(하네스가 읽음).

use std::path::Path;
use std::sync::Mutex;
use windows::Win32::System::SystemInformation::GetLocalTime;

static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// 한 줄 더한다(단계·결과 이름만).
pub fn line(s: impl Into<String>) {
    let s: String = s.into();
    LINES.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(s);
}

pub fn lines() -> Vec<String> {
    LINES.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

/// `YYYYMMDD`·`YYYYMMDD-HHMMSS` (지역 시각).
pub fn local_stamp() -> (String, String) {
    let t = unsafe { GetLocalTime() };
    (
        format!("{:04}{:02}{:02}", t.wYear, t.wMonth, t.wDay),
        format!("{:04}{:02}{:02}-{:02}{:02}{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond),
    )
}

/// 기록 파일을 쓴다(같은 이름이 있으면 프로세스 번호를 붙인다 — 덮어쓰지 않음). 실패해도 조용히 넘어간다.
pub fn write(dir: &Path, exit_code: i32) {
    let (_, stamp) = local_stamp();
    let mut text = lines().join("\n");
    text.push_str(&format!("\nexit={exit_code}\n"));
    let _ = std::fs::create_dir_all(dir);
    for name in [format!("pcdeck-setup-{stamp}.log"), format!("pcdeck-setup-{stamp}-{}.log", std::process::id())] {
        let opened = std::fs::OpenOptions::new().write(true).create_new(true).open(dir.join(name));
        if let Ok(mut f) = opened {
            use std::io::Write;
            let _ = f.write_all(text.as_bytes());
            return;
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    /// 기록 줄 모양 — 드라이브 문자·역슬래시(경로) 없음
    pub fn no_path_like_text(lines: &[String]) -> bool {
        lines.iter().all(|l| !l.contains('\\') && !l.as_bytes().windows(2).any(|w| w[0].is_ascii_alphabetic() && w[1] == b':'))
    }

    #[test]
    fn shape_check_works() {
        assert!(no_path_like_text(&["install step=write result=ok".into()]));
        assert!(!no_path_like_text(&[r"C:\Users\x".into()]));
    }
}

