//! 시험 모드 시작 프로그램 가짜 뒷단에 심는 항목 (R13 T-P — 마지막 게이트에서 T-C 의 메모리 칸("N GB"·"—" 둘 다)을 캡처하려고).
//!
//! **시험 기능 `test-winset` 빌드(와 앱 단위 시험)에만 있다**(`dashboard/mod.rs` 의 `#[cfg(any(test, feature = "test-winset"))] mod startup_demo;`) — 운영 결과물에는
//! 컴파일되지 않는다(`app/test_drift.rs` 의 문지기 시험이 소스에서 고정). 심는 곳은 메모리 안 가짜 뒷단(`FakeStartupBackend`)뿐이라 실제 시작 항목·레지스트리·
//! 시작 폴더를 읽거나 쓰지 않는다. 항목 이름·경로는 시험용으로 지은 것이다(개발자 PC 의 값 없음 — 사용자 이름 조각은 가짜 뒷단 기본값 `tester`).
//!
//! 메모리 값의 원본은 가짜 수집기 표본(`feed::fake_update` — `chrome.exe` 4.7 GB · `Code.exe` 1.8 GB · `Zoom.exe` 0.6 GB …)이다. 칸이 값을 보이려면 두 조건이
//! 같이 맞아야 한다(코어 `tools/startup/memory.rs`): 표본에 그 이름 묶음이 있고, 도는 같은 이름 프로세스의 이미지 경로가 이 항목의 경로와 같다. 그래서:
//! - 값이 보이는 항목: 크롬·화상 회의·코드 편집기(셋 다 도는 중, 경로 일치)
//! - "—" 가 보이는 항목: 안 도는 것(표본에 이름 없음) · 같은 이름이 다른 폴더에서 도는 것(경로 불일치 — 값을 지어내지 않는다) · 꺼 둔 것

use pcdeck_core::tools::startup::backend_fake::{FakeStartupBackend, sz};
use pcdeck_core::tools::startup::model::{ApprovedSlot, Location, RawValue};

const CHROME: &str = r"C:\Program Files\Google\Chrome\Application\chrome.exe";
const MEETING: &str = r"C:\Program Files\Zoom\bin\Zoom.exe";
const EDITOR: &str = r"C:\Program Files\Microsoft VS Code\Code.exe";
const SYNC: &str = r"C:\Program Files\Acme\Sync\acme-sync.exe";
/// 도는 것(`MEETING`)과 같은 파일 이름이 다른 폴더에 있는 항목 — 이름만 같고 경로가 달라 메모리 칸이 "—".
const SAME_NAME_ELSEWHERE: &str = r"C:\Tools\Zoom.exe";
const IMPORTER: &str = r"C:\Program Files\PhotoTools\import.exe";

/// 시작 항목 여섯 개를 심는다: 값이 보이는 셋(도는 중) · "—" 셋(안 돎 · 이름만 같음 · 꺼 둠). 내 계정 `Run` 자리라 켬·끔 스위치가 있다.
pub fn seed(fake: &FakeStartupBackend) {
    let files = [
        (CHROME, "Google LLC"),
        (MEETING, "Zoom Video Communications"),
        (EDITOR, "Microsoft Corporation"),
        (SYNC, "Acme Software"),
        (SAME_NAME_ELSEWHERE, "Tools Collective"),
        (IMPORTER, "PhotoTools"),
    ];
    for (path, company) in files {
        fake.put_file(path, Some(company));
    }
    fake.add_run(Location::HkcuRun, "Chrome", sz(&format!(r#""{CHROME}" --no-startup-window"#)));
    fake.add_run(Location::HkcuRun, "Meeting", sz(&format!("{MEETING} --autostart")));
    fake.add_run(Location::HkcuRun, "Editor", sz(&format!(r#""{EDITOR}""#)));
    fake.add_run(Location::HkcuRun, "Acme Sync", sz(&format!("{SYNC} /background")));
    fake.add_run(Location::HkcuRun, "Meeting Helper", sz(SAME_NAME_ELSEWHERE));
    fake.add_run(Location::HkcuRun, "Photo Importer", sz(IMPORTER));
    // 꺼 둔 항목(`StartupApproved` 첫 바이트 03)
    fake.put_approved(ApprovedSlot::HkcuRun, "Photo Importer", RawValue::binary(&[3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
    // 지금 도는 프로세스의 이미지 경로 — `MEETING` 은 도는데 `SAME_NAME_ELSEWHERE`(같은 파일 이름)는 도는 경로가 아니다
    fake.set_running(&[CHROME, MEETING, EDITOR]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::FakeScenario;
    use pcdeck_core::db::Database;
    use pcdeck_core::home::{DataHome, ENV_HOME, MapEnv, ProtectedRoots, RunMode};
    use pcdeck_core::i18n::Lang;
    use pcdeck_core::ipc::tools::startup::{StartupCommand, handle_with_memory};
    use pcdeck_core::json::Value;
    use pcdeck_core::tools::startup::StartupService;

    const GIB: f64 = (1u64 << 30) as f64;

    fn home(name: &str) -> DataHome {
        let root = crate::test_dir::fresh_path("pcdeck-bin-unit-startup-demo", name);
        crate::test_dir::own(&root);
        std::fs::create_dir_all(&root).unwrap();
        DataHome::resolve(
            RunMode::Test,
            &MapEnv::default().with(ENV_HOME, root.as_os_str()),
            ProtectedRoots { production: std::env::temp_dir().join("pcdeck-bin-unit-fake-prod"), others: Vec::new(), broad: Vec::new() },
        )
        .unwrap()
    }

    /// 심은 항목 + 가짜 수집기 표본으로 만든 목록: 값이 보이는 항목 셋(표본 값 그대로)과 "—"(null) 셋이 함께 있다.
    #[test]
    fn demo_items_show_both_a_number_and_a_dash() {
        let fake = FakeStartupBackend::new();
        seed(&fake);
        let now = pcdeck_core::now_ms();
        let db = Database::open(&home("both"), pcdeck_core::APP_VERSION, now).expect("시험 DB");
        let procs = crate::feed::fake_update(FakeScenario::Normal, 0, now).processes.expect("가짜 표본");
        let svc = StartupService::new(fake);
        let list = handle_with_memory(&svc, db.conn(), StartupCommand::List, now, Lang::Ko, Some(&procs)).expect("목록");
        let entries = list.get("entries").and_then(Value::as_array).expect("entries");
        let mem = |name: &str| {
            entries
                .iter()
                .find(|e| e.get("name").and_then(Value::as_str) == Some(name))
                .unwrap_or_else(|| panic!("{name} 없음"))
                .get("memory_bytes")
                .cloned()
                .unwrap_or(Value::Null)
        };
        let gb = |name: &str| mem(name).as_i64().map(|b| (b as f64 / GIB * 10.0).round() / 10.0);
        assert_eq!((gb("Chrome"), gb("Meeting"), gb("Editor")), (Some(4.7), Some(0.6), Some(1.8)), "도는 셋은 표본 값 그대로");
        for dash in ["Acme Sync", "Meeting Helper", "Photo Importer"] {
            assert_eq!(mem(dash), Value::Null, "{dash}: 값을 지어내지 않는다(—)");
        }
        // 꺼 둔 항목은 목록에서 꺼짐으로 보인다
        let off = entries.iter().find(|e| e.get("name").and_then(Value::as_str) == Some("Photo Importer")).unwrap();
        assert_ne!(off.get("state").and_then(Value::as_str), Some("enabled"), "{off:?}");
    }

    /// 심는 곳은 가짜 뒷단뿐: 심은 뒤에도 쓰기 일지가 비어 있다(읽기만 했다).
    #[test]
    fn seeding_only_fills_the_memory_fake() {
        let fake = FakeStartupBackend::new();
        seed(&fake);
        assert!(fake.writes().is_empty());
    }
}
