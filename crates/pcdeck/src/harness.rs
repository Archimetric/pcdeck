//! 시험 하네스 규약 (R0 `spikes/harness` 와 같은 모양) — **시험 모드(`PCDECK_HOME`)에서만** 쓴다.
//!
//! - `PCDECK_HOME\events.log`: 막대·패널·자기 검사·DPI·전체 화면 양보 등 관찰값 한 줄씩 (시험 모드)
//! - `PCDECK_HOME\clicks.log`: 막대가 받은 마우스 버튼마다 한 줄 (`--test-harness` 일 때만, 시작 시 만든다)
//! - `PCDECK_HOME\control\quit.txt` 에 `quit` → 정상 종료
//! - `PCDECK_HOME\control\command.txt` → 줄마다 명령 하나 (app.rs `run_command`):
//!   `quit` · `dpi <n>` · `display` · `set <key>=<value>` · `panel open|close|pin` · `bar hide|show|retry` ·
//!   `glitch` · `dashboard` · `settings` · `presentation toggle` · `selfcheck` · `dump` ·
//!   `dashboard open [home|settings|diagnostics]` · `dashboard close` · `dashboard eval <한 줄 JS>` (결과는 events.log `dashboard-eval`) ·
//!   `safemode clear`(트레이 "안전 모드 해제" 와 같은 경로) · `alerts release`(트레이 "알림 다시 받기") ·
//!   `bubble close|later`(말풍선 [닫기]·[1시간 뒤에] 와 같은 경로) ·
//!   `fgoverride <hwnd>|off` (전체 화면 판정이 전경 창 대신 그 창을 본다 — 사용자의 전경 창을 빼앗지 않는 시험용) ·
//!   R2-T3a 작업 모드: `mode req <IF-09 JSON>`(대시보드와 같은 입구, 응답은 `mode-reply`) · `mode revert`(트레이 "모드
//!   되돌리기") · `mode crashat <엔진 경계>|off`(그 경계에서 자기 프로세스 종료 — AC-08) · `mode dump` ·
//!   `click <panel|preview|bubble> <버튼 글자>`(그 버튼 가운데에 WM_LBUTTONUP 을 게시 — 실제 마우스 아님) ·
//!   R2b 위젯: `widget req <IF-09 JSON>`(패널 버튼과 같은 입구, 메모 응답은 개수만 기록) · `widget check`(분 경계 깨우기) ·
//!   `widget dump` · 패널 위젯 버튼은 `click panel 25분|일시정지|재개|취소|저장`. 메모 글자는 명령으로 넣지 않는다(명령 줄이
//!   events.log 에 남으므로) — 시험은 입력 칸 창에 WM_CHAR 를 게시한다(`dump note-edit hwnd_dec=`).
//!   R7-S1 덱: `click deck prev|toggle|next|youtube|claude`(음악 버튼·[YouTube Music 열기]·Claude 타일) ·
//!   `media fake none|playing|paused|unavailable`(시험 모드 가짜 음악 공급자 — 실제 세션은 쓰지 않는다) · `media dump` ·
//!   `clock set YYYY-MM-DD HH:MM:SS` · `clock advance <초>` · `clock off`(예약 판정·오늘 일정의 현지 시각 — 시험 모드에서만).
//!   `dump` 에 `dump deck buttons=[이름@x,y …] tiles=[…]`(실제 마우스 시험이 누를 화면 좌표)와 `dump media` 가 더해졌다.
//!   R7 S4: `dump calendar`(상태 이름·개수·요청 수 — 주소·제목 없음). cargo 기능 `test-calendar` 빌드에서만 `calendar inject <파일>|none`
//!   (가짜 가져오기가 돌려줄 일정 파일 — 네트워크 0, release 결과물에는 없다). 캘린더 주소가 들 수 있는 명령 줄은 원문을 기록하지 않는다.
//!   R7 S6 막대 배치: `monitors`(지금 모니터 목록 `monitors list=[장치#번호:사각형:primary:virtual …]`) · `appbar fullscreen on|off`(셸의
//!   `ABN_FULLSCREENAPP` 을 막대 창에 게시 — 띠로 등록 중일 때만, 알림 처리 길 확인용). 모양·모니터는 `set bar_shape=strip`·
//!   `set bar_monitor=\\.\DISPLAY2`. `dump bar` 에 `shape= anchor= monitor= monitor_index= fell_back= appbar_registered= abn_fullscreen=
//!   spans=[묶음번호:x0-x1 …]`(화면 좌표, 글자 없음)가 더해졌다.
//!   R13-T-A2a 화면 테마: `theme os hc=<0|1> light=<0|1>`(Windows 고대비·앱 모드 대신 쓸 값 — 실제 Windows 설정은 바꾸지 않는다) ·
//!   `theme os real`(다시 실제 상태). 테마 고르기는 `set ui_theme=auto|dark|light`. 바뀌면 `ui-theme-changed theme=…` 기록.
//!   R13-T-P 캡처용(cargo 기능 `test-winset` 빌드에서만 — release 결과물에는 이 명령도 없다): `drift inject <n>`(가짜 Windows 설정 뒷단에서 적용된 내 계정
//!   항목 n 개를 "되돌려진" 상태로 만들고 점검을 지금 한 번 — 막대 알림·Windows 설정 탭 "원래대로 돌아간 설정" 줄이 보인다. 실제 레지스트리·Windows 설정 무접촉.
//!   기록 `drift-inject requested= changed= check_queued=`). 같은 빌드의 시험 모드 시작 프로그램 가짜 뒷단에는 가짜 항목 여섯 개가 심겨 있다.
//!
//! 제어 파일은 시작한 **뒤** 바뀐 것만 읽는다(이전 실행의 `quit` 가 남아 있어도 바로 끝나지 않게).
//! 운영 모드에는 이 파일들이 없다(데이터 폴더에 시험 로그를 남기지 않는다).

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// UTC ISO-8601 밀리초, 예: 2026-11-05T18:31:40.529Z.
pub fn iso_now() -> String {
    let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    iso_from(d.as_secs() as i64, d.subsec_millis())
}

fn iso_from(secs: i64, ms: u32) -> String {
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    // civil-from-days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{ms:03}Z", sod / 3600, (sod / 60) % 60, sod % 60)
}

pub struct Logs {
    events: PathBuf,
    clicks: Option<PathBuf>,
}

impl Logs {
    /// `clicks` = `--test-harness`. clicks.log 는 시작할 때 만든다(시험이 파일 없음을 '판정 불가'로 본다).
    pub fn open(home: &Path, clicks: bool) -> Logs {
        let clicks = clicks.then(|| home.join("clicks.log"));
        if let Some(c) = &clicks {
            let _ = OpenOptions::new().create(true).append(true).open(c);
        }
        Logs { events: home.join("events.log"), clicks }
    }

    fn append(path: &Path, line: &str) {
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "{} {}", iso_now(), line);
        }
    }

    pub fn event(&self, text: &str) {
        Self::append(&self.events, text);
    }

    pub fn click(&self, text: &str) {
        if let Some(c) = &self.clicks {
            Self::append(c, text);
        }
    }
}

/// 제어 파일 하나 감시. 수정 시각 또는 내용이 바뀌면 새 내용을 돌려준다.
pub struct ControlFile {
    path: PathBuf,
    last: Option<(SystemTime, String)>,
}

impl ControlFile {
    pub fn new(path: PathBuf) -> ControlFile {
        let last = Self::read(&path);
        ControlFile { path, last }
    }

    fn read(path: &Path) -> Option<(SystemTime, String)> {
        let mtime = fs::metadata(path).and_then(|m| m.modified()).ok()?;
        let text = fs::read_to_string(path).ok()?;
        Some((mtime, text))
    }

    pub fn poll(&mut self) -> Option<String> {
        let now = Self::read(&self.path);
        if now.is_some() && now != self.last {
            self.last = now.clone();
            return now.map(|(_, t)| t);
        }
        None
    }
}

/// 시험 모드 제어 파일 묶음.
pub struct Control {
    quit: ControlFile,
    command: ControlFile,
}

impl Control {
    pub fn new(home: &Path) -> Control {
        let dir = home.join("control");
        let _ = fs::create_dir_all(&dir);
        Control { quit: ControlFile::new(dir.join("quit.txt")), command: ControlFile::new(dir.join("command.txt")) }
    }

    /// 새로 들어온 명령들 (빈 줄 제외, 앞뒤 공백 제거).
    pub fn poll(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(t) = self.quit.poll()
            && t.trim().eq_ignore_ascii_case("quit")
        {
            out.push("quit".to_owned());
        }
        if let Some(t) = self.command.poll() {
            out.extend(t.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_format() {
        assert_eq!(iso_from(0, 0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso_from(1_762_367_500, 529), "2025-11-05T18:31:40.529Z");
    }

    #[test]
    fn control_reads_only_changes_after_start() {
        let dir = crate::test_dir::fresh_path("pcdeck-bin-unit-control", "t");
        let _guard = crate::test_dir::TestDir::adopt(dir.clone()); // 시험이 끝나면(패닉 포함) 지운다(R-018)
        fs::create_dir_all(dir.join("control")).unwrap();
        fs::write(dir.join("control").join("quit.txt"), "quit").unwrap();
        let mut c = Control::new(&dir);
        assert!(c.poll().is_empty(), "이전 실행의 quit 는 무시");
        fs::write(dir.join("control").join("command.txt"), "dump\n\n  dpi 144 \n").unwrap();
        assert_eq!(c.poll(), vec!["dump".to_owned(), "dpi 144".to_owned()]);
        assert!(c.poll().is_empty());
    }
}
