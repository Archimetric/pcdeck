# crates/pcdeck — 실행 파일 (막대·펼침 패널·트레이·전역 단축키·작업 모드 화면)

R1-T3·T4·T5 + R2-T3(a·b·c) + R2c + R2b(위젯 타이머·메모) 결과물. 대시보드(WebView2)는 열 때만 뜨는 `src/dashboard/` 이고 화면 파일은 저장소 `ui/dashboard/` 에 있다.
작업 모드 화면(막대·패널·트레이·미리보기·말풍선)은 `src/modes_ui/`, 엔진은 core `pcdeck_core::modes`.

## 막대 그리기 방식: Win32 + GDI (Direct2D 아님)

| 기준 | GDI | Direct2D(+DirectWrite) |
|---|---|---|
| 상주 메모리 | R0 S-1 실측: 같은 GDI 막대 1.0 MiB(Private WS) | d2d1·dwrite·D3D 장치 DLL 과 장치 자원이 더 실린다(측정 안 함) |
| 외부 부품 | 없음 (`windows` 크레이트 기능만) | 없음, 단 `Win32_Graphics_Direct2D`·`DirectWrite` 바인딩이 커진다 |
| 둥근 모서리 | 창 영역(`SetWindowRgn`)이 어차피 1비트 경계 — 안티에일리어싱 이득이 창 가장자리에서는 없다 | 같음 (클릭 통과는 창 영역이 정하므로 레이어드 창을 쓰지 않는 한 같은 제약) |
| 한글 | 맑은 고딕 + ClearType 으로 선명 (R0 S-8b 에서 개발자 확인 "다 정상") | 더 부드러운 서브픽셀 배치 |
| DPI | 글꼴을 DPI 마다 픽셀 높이로 새로 만든다 — 단순 | 같음 |

막대는 글자 몇 개와 점 하나다. 상주 메모리 상한(100 MiB, F-D2)을 회차마다 재야 하는 앱이라 더 가벼운 GDI 를 골랐다.
레이어드(반투명) 창은 "보이지 않는 부분이 클릭을 삼키는" 구조를 다시 들일 여지가 있어 쓰지 않는다(오버레이 플레이북).

## 창 구조 (F-01.1·.12, 오버레이 플레이북)

- 막대·패널 공통: `WS_POPUP` + `WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`, `WM_MOUSEACTIVATE → MA_NOACTIVATE`,
  `SW_SHOWNOACTIVATE`. 창 사각형 = 보이는 크기, 창 영역 = 둥근 사각형(알약은 반지름 = 높이/2).
- 막대 360×28 DIP, 주 모니터 위 가운데. 125% = 450×35, 150% = 540×42 (물리 px).
- 패널 360×508 DIP(R1 318 + 작업 모드 칸 68, R2-T3a + 위젯 칸 122, R2b), 막대 아래 4 DIP. `WS_CLIPCHILDREN` — 메모 입력 칸(자식 EDIT)을
  패널 그리기(창 전체 BitBlt)가 덮지 않게. 막대 누르기 또는 0.4초 올려 두기로 열고, 포인터가 막대·패널 밖으로
  나가고 1.5초 → `DestroyWindow`. [고정] 이면 자동으로 닫지 않는다. 버튼은 직접 그린다(BUTTON 컨트롤은 초점을 가져감).
- 주 창 `pcdeck-main` 은 보이지 않는 창으로, 트레이 콜백·전역 단축키·공급원 깨우기·단일 인스턴스 신호를 받는다.
- 창 텍스트 = 접근성 이름 = 그린 글자와 같은 문구(발표 모드 가림 포함) — 화면 낭독기와 시험(AC-54)이 같은 것을 본다.

## DPI (R0 S-8b 결함 수정)

- Per-Monitor V2 (`SetProcessDpiAwarenessContext`, 어떤 창보다 먼저).
- `WM_GETDPISCALEDSIZE` 에 우리 크기를, `WM_DPICHANGED` 에서는 wParam 의 새 DPI 로 크기·위치·둥근 영역·글꼴을 **새로**
  계산한다(이전 값에 비율을 곱하지 않는다 → 왕복 뒤 정확히 원래 값). `WM_DISPLAYCHANGE` 는 모니터 DPI 를 다시 읽어 같은 경로.
- 배치 300 ms 뒤 창 사각형·`GetWindowRgnBox` 를 다시 읽어 기대값과 다르면 최대 2번 다시 걸고, 그다음 자기 검사.
- 글자 너비는 실제 글꼴로 재서 가장 긴 내용(100%·"알 수 없음"·디스크 칩 4자리·발표 표시)도 안쪽 여백 안에 드는지 기록한다.
  넘치면 디스크 칩부터 뺀다(기록 남김).

## 자기 검사 (F-01.9)

처음 표시·DPI·모니터 변경 직후, 보이는 알약 가장자리 바깥 1px(좌·우·아래 3곳·위)과 아래 3px, 둥근 모서리 바깥 4곳에서
`WindowFromPoint` → 막대 자신이면 실패: 막대 숨김 + `event_log hit_test_failed`(`monitor_index`, `bar_shape`) + 트레이 경고
말풍선. 알약 가운데에서도 막대가 안 나오면(다른 창이 덮음) "판정 보류"로 숨기지 않는다. 해제 = 트레이 "막대 다시 시도".

## 캡처 제외·발표 모드·전체 화면 양보

- `capture_exclude`(기본 켜짐): 막대·패널에 `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)` 후 `GetWindowDisplayAffinity`
  로 확인. 확인된 값으로만 IF-08 ack. 실패하면 `capability_probe(capture_exclude)` 를 남기고 설정은 "적용 대기"로 남는다.
  숨겼다 다시 보일 때 다시 읽어 빠졌으면 다시 건다.
- `presentation_mode`: `on` 이면 패널 프로그램 이름을 `●●●` 로, 막대 맨 앞에 흐린 고리(○) 하나. `auto_apps` 는
  `presentation_apps` 의 프로그램이 프로세스 표에 있을 때. 트레이 메뉴에서 한 번에 끈다.
- 전체 화면(F-01.7): 1초마다 `SHQueryUserNotificationState`(3 = D3D 전체 화면이면 숨김, 2 는 프레젠테이션 설정과 구분
  못 하므로 단독으로 안 씀) + 전경 창 사각형이 막대 모니터 전체를 덮는지. 바탕 화면·작업 표시줄·작업 보기·제목 표시줄 있는
  최대화 창·다른 모니터·자기 창은 제외. 근거는 `src/fullscreen.rs` 머리말.

## 끊김 표시·단축키·트레이

- 끊김 표시: 패널 버튼·트레이 메뉴·전역 단축키(기본 Ctrl+Alt+Shift+G, 충돌 시 F9→F10) → `event_log glitch_marker`
  (`symptom=unspecified`, `source=button|hotkey`, 화상회의 프로그램이 프로세스 표에 있으면 `zoom_running=1`, 표가 없으면 키 없음)
  + 막대 점 한 번 흰색 깜빡임(350 ms). 소리·글자 없음.
- 막대 숨기기/보이기: 트레이 메뉴 또는 Ctrl+Alt+Shift+B(충돌 시 F11→F12). 다시 보이는 길은 트레이 메뉴에 언제나 있다.
- 단축키를 하나도 못 얻으면 `capability_probe(hotkey_glitch_marker|hotkey_bar_toggle, result=error, code)`.
- 트레이 아이콘 = 상태 색 원(실행 중에 그림), 툴팁 = "pcdeck · 메모리 62% 정상 · …".

## 값 공급 (R1-T4 — 실제 수집기 연결)

`src/feed.rs` 의 `FeedSender` 가 유일한 입구다. 공급원 선택은 `app.rs` `start_source` 한 곳.

- 기본 = 실제 수집기(core `collector::spawn`, **별도 DB 연결**). 싱크는 틱(5초)마다 `Overview` 만 보낸다.
  프로세스 표는 UI 가 받을 때 `CollectorHandle::latest_processes()`(마지막 표본 시각의 묶음 전체)로 채운다.
- `--fake-data[=normal|caution|danger|unknown|cycle]` = 시험·데모용 가짜(프로세스 표 포함).
- **막대 표시값(`BarView`)은 화면 쪽 `refresh_views` 한 곳에서만** 만들고 막대의 `RedrawGate` 가 다시 그릴지 정한다(F-01.2).
  수집기 쪽의 `BarView`·`RedrawGate`·`latest_bar`·`invalidate_redraw`·`set_disk_chip_forced`·`set_presentation_active` 는
  지웠다 — 그 입력(디스크 칩 강제·발표 모드·DPI 로 다시 만든 막대)은 모두 화면이 쥐고 있다. 수집기에 남은 화면 쪽 호출:
  `settings_changed()`(설정 적용 때), `set_open_alert_count()`(알림 수), `set_dashboard_open()`(T5).
- 용량 "GB" = 2^30 바이트(탐색기와 같은 숫자) — `text.rs` 머리말.

## 알림 (R1-T4 — F-01.5·F-01.13, core `alerts`)

- 화면 스레드가 개요마다 `AlertEngine::observe` → `alerts` 행(화면 쪽 DB 연결). 규칙·경계값·쿨다운·탈출구 표는 core
  `alerts/mod.rs` 머리말. `pressure_commit` 85% 60초 / 30분 쿨다운 / 75% 미만 `expired`, `disk_low` 15%·20 GB / 24시간.
- 말풍선(`src/notify/`): 막대 바로 아래, 너비 = 알약 너비, 72 DIP, 창 = 보이는 크기 + 둥근 영역, NOACTIVATE, 캡처 제외.
  [1시간 뒤에] = `snoozed`, [닫기] = `dismissed`, 30초 손대지 않으면 말풍선만 닫힘(행은 `open`).
  패널이 열려 있거나 막대가 안 보이면 미뤄 두었다가 띄우고, 발표 모드면 띄우지 않는다(막대 색 변화만 — F-01.15).
- `disk_low` 가 떠 있는 동안(열림·미룸) 디스크 칩을 강제로 보인다(F-01.16).
- 트레이 "알림 다시 받기 (미룸·쿨다운 해제)" — 막는 상태가 있을 때만 보인다(F-00.10 해제 요소).

## 안전 모드 (R1-T4 — F-01.10, AC-04, core `safemode`)

- 판정 = 데이터 폴더 `run-state.txt` 의 실행 중 표식(시작 때 쓰고 정상 종료 때 지움). 3분 안에 3번 남아 있으면 다음 시작은
  막대·수집기·단축키 없이 트레이만 + 트레이 말풍선 안내. 근거·형식은 core `safemode/mod.rs` 머리말.
- 탈출구: ① 트레이 "안전 모드 해제 (다음 시작에 막대 표시)" ② IF-09 `safemode.clear`(T5 대시보드) ③ 24시간 뒤 시작은 보통
  시작 ④ 시계가 5분 넘게 되돌아가면 만료. 들어가기·정상 종료·해제 때 카운터를 비운다.

## 대시보드 (R1-T5 — WebView2, 열 때만)

패널 [대시보드 열기]·[설정]·트레이 "대시보드 열기" → `links::open_dashboard(tab)` → `dashboard::open`. 단일 창(열려 있으면 앞으로 가져오고
`navigate` 푸시로 탭 전환). 일반 최상위 창(작업 표시줄에 보이고 포커스를 받음), 캡처 제외는 `capture_exclude` 설정을 따른다(열려 있는 동안
설정을 바꿔도 적용). 열고 닫을 때 `app::set_dashboard_open`.

| 파일 | 역할 |
|---|---|
| `dashboard/mod.rs` | 창·열기/닫기/앞으로·`WM_DESTROY` 파괴 순서(웹뷰 참조 놓기 -> 컨트롤러 `Close` -> 환경 놓기), 앱이 나눠 준 모드 엔진 보관, `WM_DASH_REPLY`(작업 스레드 응답을 페이지로 + 저장·삭제 뒤 `links::modes_changed_elsewhere`) |
| `dashboard/webview.rs` | 환경·컨트롤러, 보안 설정, 탐색·새 창·권한·자원 요청 처리, 웹 메시지 수신 (근거 표 = 파일 머리말). 동작 모드 명령은 `links::mode_request` 로 |
| `dashboard/bridge.rs` | IF-09 다리(순수 — 시험 대상): 문자열 한 건 -> core `decode_any` -> R1 명령은 `Host`, 모드 명령은 길 셋(조회·편집 = 작업표 / 적용·되돌리기·그대로 두기·완료로 표시·다시 실행 = 앱 모드 작업 줄 / 카운트다운 취소 = 거부) — 표는 파일 머리말 |
| `dashboard/bridge/mode_tests.rs` | 다리의 모드 명령 시험(가짜 Windows + 진짜 엔진·DB) |
| `dashboard/jobs.rs` | 조회·편집 모드 명령의 작업 스레드(동시 4개, 응답은 화면 스레드로 되돌림, 창 세대로 거름) |
| `dashboard/host.rs` | 명령이 닿는 앱 쪽. 개요·프로세스 표는 막대에 먹이는 `App::latest` 를 그대로 돌려준다. 모드 엔진은 앱이 나눠 준 것만(없으면 — 안전 모드 — 거부, 자기 엔진을 만들지 않음) |
| `dashboard/assets.rs` | `ui/dashboard/*` 를 `include_bytes!` 로 실행 파일에 포함 + CSP 헤더 |
| `dashboard/policy.rs` | 허용 주소·출처 (순수) |

화면 파일(`ui/dashboard/`) 중 작업 모드 탭: `modes.js`(목록·미리보기 [적용]·기록 단추·주기 갱신) · `modes-runs.js`(복구 안내·미리보기·실행 기록 표와
[되돌리기]·[완료로 표시]·[다시 실행]·[그대로 두기]) · `modes-edit.js`(편집 화면, 전원 계획 칸은 `modes.power_plans` 가 고를 수 있다고 할 때만) ·
`modes-rows.js`(후보 행 — 미리 체크 없음) · `modes-protect.js`(사용자 보호 목록) · `modes-info.js`(고정 문구·사전).

- **페이지 주소**: `https://appassets.pcdeck.example/` (`.example` = 예약 도메인, DNS 에 없음). 파일은 `WebResourceRequested`(필터 `*`)로 메모리에서
  내주고, 그 밖의 모든 요청은 403. 디스크의 `ui/` 폴더가 없어도 열리고 설치 뒤 파일을 바꿔치기할 수 없다.
- **IF-09 다리**: 페이지 -> 본체는 `chrome.webview.postMessage(문자열)` 한 건 = 요청 봉투 한 건(`{"v":1,"id","cmd","args"}`), 본체 -> 페이지는
  `PostWebMessageAsString`(응답 `{"id","ok"|"error"}`, 푸시 `{"event","data"}`). `Source` 가 앱 주소가 아니거나 문자열이 아닌 메시지는 버린다.
  페이지는 DB·파일·네트워크에 직접 닿지 않는다(03 §5.10 규칙 ①). 발표 모드면 `processes.top` 의 이름이 본체에서 `●●●` 로 바뀐 채 간다.
- **보안**: 탐색은 앱 주소만(`NavigationStarting` 취소), 새 창 차단, 모든 권한 요청 거부, CSP(`default-src 'none'; script-src 'self'; connect-src 'none'
  …`, 인라인 없음). release 에서 개발자 도구·기본 컨텍스트 메뉴·브라우저 가속 키 끔. 항상 끔: 호스트 개체·스크립트 대화상자·상태 표시줄·기본 오류
  페이지·비밀번호/자동 채우기·스와이프·확대/축소.
- **브라우저 인자(`BROWSER_ARGS`)는 측정으로 정했다** (2026-11-06, 이 PC, release):
  ① **런타임 자체의 통신** — 기본 설정으로는 대시보드가 열린 동안 `msedgewebview2.exe` 가 Microsoft 주소로 TCP/UDP 443 연결을 맺었다(우리 코드가 아님).
  `--disable-background-networking --disable-component-update --disable-sync --no-pings --disable-domain-reliability
  --disable-client-side-phishing-detection --disable-quic` 로 같은 조건에서 120초 관찰 동안 0건. 런타임이 바뀌면 R6 의 AC-29 점검에서 다시 확인한다.
  `--host-resolver-rules="MAP * ~NOTFOUND"` — 페이지에서 일부러 외부 접속(탐색·새 창·fetch·이미지·`link rel=preconnect`)을 시도하면 요청은 막혀도 DNS 조회와
  TCP 연결(preconnect)이 나갔다(실측: 시도 호스트가 DNS 캐시에 남고 Cloudflare 주소로 연결). 이 규칙으로 같은 시도 뒤 연결 0건·DNS 흔적 0건(페이지는 메모리에서 내주므로 영향 없음).
  ② **열린 동안 메모리** — `--disable-gpu` 없이는 GPU 프로세스(61 MiB) 때문에 웹뷰 트리 115 MiB + 본체 8 = 약 123 MiB(R0 스파이크 91~96 MiB 보다 큼, 화면
  내용과 무관 — DOM 을 비워도 113 MiB). `--disable-gpu`(소프트웨어 렌더링)로 웹뷰 트리 62 MiB + 본체 8 = 약 68 MiB. 닫은 뒤 상주 7~8 MiB.
- **사용자 데이터 폴더**: `<데이터 폴더>\webview2` (시험 때는 `PCDECK_HOME` 안).
- **닫기**: 창 파괴 -> `ICoreWebView2Controller::Close` -> 환경 놓기. 닫은 뒤 웹뷰 프로세스 0(R0 S-1과 같은 방식).
- 시험 모드 제어 파일 명령: `dashboard open [home|settings|diagnostics]` · `dashboard close` · `dashboard eval <한 줄 자바스크립트>`(결과는 events.log
  `dashboard-eval result=`). 운영 모드에는 제어 파일이 없다.

## 일괄 최적화 — 패널·막대·알림 (R2c-T3a — F-18.1~F-18.10, IF-09 `optimize.*`, core `modes::optimize`)

- 패널 "작업 모드" 제목 줄 오른쪽 [일괄 최적화](패널 높이 그대로) → **아무것도 실행하지 않고** 미리보기 카드(작업 모드
  미리보기와 같은 카드 자리·같은 창 구조). ① 대상 수·작업 집합 합 + F-18.4 문구(core 상수, 카드 안에서 줄바꿈) / ② 고른
  목록·각 커밋·예상 확보 + 저장 안내 / 지금 커밋 차지·사용 중 메모리. [① 실행]·[② 실행] 은 따로 누른다.
- 버튼 상태는 미리보기 필드로만 정한다: ① = `blocked` 없음 + 토큰 + 대상 있음, `meeting_warning` 이면 경고 줄 + 누르면
  한 번 더 확인(`confirm_meeting:true`). ② = 빈 목록이 아니고 닫을 줄이 있음 — 비었으면 "닫을 앱을 먼저 고르세요" +
  [고르러 가기](대시보드 `#optimize`). 실행이 실패하면(토큰 만료·회의 확인 필요 등) 미리보기를 새로 받아 다시 판정한다(래치 없음).
- 실행은 느린 작업 줄(UI 스레드 밖, 10초 이상)에서. 그동안 `Busy::Optimizing` — 막대 "일괄 최적화 ① 실행 중", 패널의 다른
  모드 버튼·[일괄 최적화] 는 누를 수 없다. 결과 카드 "커밋 차지 A → B GB · 사용 중 메모리 X → Y GB"(GB = 2^30, 소수 1자리)
  + 요약. ① 은 F-18.4 문구를 다시, 그리고 `recheck_due_at_ms` 에 **느린 줄의 한 번짜리 예약**(새 스레드·타이머 없음 —
  `worker.rs` 머리말)으로 `Engine::optimize_trim_recheck` → 결과 카드가 열려 있으면 "5분 뒤 사용 중 메모리 Z GB (다시 늘어난
  양 W GB)" 를 덧붙이고, 닫혀 있으면 기록만. pcdeck 이 먼저 꺼지면 아무것도 하지 않는다(core 가 `Missed`).
- ② 는 `active` 로 끝난다 — 막대 "일괄 최적화 ② N분", 패널·트레이 [되돌리기] 는 작업 모드(R2)와 같은 길(`modes.revert`).
- 압박 알림(F-01.5) 말풍선 왼쪽 아래 [일괄 최적화 열기] → 말풍선만 닫고(알림 행은 `open`) 패널 + 미리보기 카드. **실행하지
  않는다**(F-18.9) — `optimize.rs` 의 시험이 소스로 확인(실행 명령을 만드는 곳 1곳 = 카드 버튼 처리, 알림·트리거·트레이·
  시험 제어 파일에는 0, 음성 대조군 포함). 기존 작업 모드 트리거(F-02.14)는 그대로.
- **기준 상태로 되돌리기**(R-048 — F-18.11~F-18.14): 같은 카드 둘째 버튼 줄 [기준 상태로](저장한 기준이 있을 때) [지금을 기준으로 저장]
  (있으면 한 번 더 확인). [기준 상태로] → 기준에 없는 앱 줄(■/□ — 줄을 누르면 체크가 바뀜, 최대 10줄) → [체크한 앱 닫기] → 닫기 + ① → 결과
  카드. 앞선 ②·기준 실행이 적용 중이면 새 실행이 넘겨받는다(카드가 미리 알림). 발표 모드에서는 이름이 가려져 실행을 막는다.
- 트레이에는 항목을 더하지 않았다: 카드는 막대 아래에 붙어 막대가 숨은 동안(트레이 메뉴가 주로 쓰이는 때) 띄울 수 없고,
  트레이 메뉴는 "막대를 다시 보이는 길·안전 모드" 탈출구 위주라서. 여는 길은 패널 버튼·압박 알림 링크 둘.

| 파일 | 역할 |
|---|---|
| `modes_ui/optimize.rs` | 흐름: 열기(미리보기 둘 — 빠른 줄) → 카드 단계(미리보기·회의 확인·실행 중·결과) → 실행(느린 줄) → 결과·5분 뒤 값 |
| `modes_ui/optimize_model.rs` | 카드 글·버튼(순수 — 단위 시험: 원문 문구·빈 ② 비활성·경고·추가 확인·`blocked`·GB 서식·DPI 별 버튼 배치) |
| `modes_ui/optimize_baseline.rs`·`optimize_baseline_model.rs` | 기준 상태로 되돌리기의 흐름 / 카드 글·버튼·누를 수 있는 앱 줄(R-048) |
| `modes_ui/worker.rs` | `optimize.*` 줄 나누기(실행 = 느린 줄), 5분 뒤 값 예약(느린 줄 `recv_timeout`) |
| `modes_ui/card.rs` | 긴 줄 줄바꿈(`layout_measured` — 실제 글꼴로 잼, 창 텍스트는 원문 그대로) |
| `modes_ui/model.rs` | `Busy::Optimizing`, 일괄 최적화 ② 실행 이름("일괄 최적화 ②") |
| `panel/model.rs`·`panel/mod.rs` | [일괄 최적화] 버튼(제목 줄 오른쪽) |
| `notify/model.rs`·`notify/mod.rs`·`notify/flow.rs` | 압박 알림 [일괄 최적화 열기] (`ACT_OPTIMIZE` → `Action::OpenOptimize`) |
| `links.rs` | `DashboardTab::Optimize` = `#optimize`(대시보드 탭은 T3b) |

## 위젯 — 타이머·메모 (R2b — F-10.1·F-10.2, AC-50·51, core `widgets`)

- **막대 ⑤**: 진행 중 "남은 18분"(올림 — 24분 59초 = 25분), 일시정지 "멈춤 18분", 끝나면 5분 동안 "타이머 끝"(주의 색) — 발표 모드면 글자 없이
  주의 색 점 "●"(F-01.15). 모드 칩 뒤·디스크 칩 앞. 넘치면 디스크 칩 → (짧은 글자 "18분"·"‖18분"·"끝" 로 바꿔 보고) → 타이머 순으로 뺀다
  (`bar::layout::arrange`, 그린 글자와 자기 검사가 같은 함수). 창 텍스트는 짧게 그려도 원래 문구("남은 18분")다. 자기 검사 기록에
  `worst_timer_*`(가장 긴 모드 + "남은 180분"), 실제 글꼴 시험 `bar::tests::worst_case_with_timer_keeps_timer_at_each_dpi`(100% 위험 + "녹화 모드
  999분" + 직접 확인 + 디스크 칩 4자리 + 발표 표시에서도 타이머는 짧은 글자로 남음, 모드가 없으면 아무것도 빠지지 않음).
- **다시 그리기 = 분 경계에서만**: 주 창 타이머 `widgets_ui::WIDGET_TIMER`(5)를 다음 표시 변화 시각(최대 1분, 마지막 1분이면 종료 시각)에 한 번
  걸고, 울리면 다시 계산·다시 건다. 1초 타이머 없음. 개요 수신(5초)마다 메모리 값으로 "종료 시각 지났나" 만 본다(잠자기 뒤 늦은 깨우기 대비).
- **재시작 이어 가기·만료 한 번**: 시작 때 `widgets_ui::init` 이 `running` 행을 읽고(벽시계 기준 남은 시간), core `timer::take_expired`(UPDATE 로
  `running → done` 을 바꾼 행만 돌려줌)로 꺼져 있던 사이에 끝난 것을 한 번 알린다. 다음 시작에는 행이 `done` 이라 0회.
- **끝남 알림**: 기존 알림 말풍선 길(`notify::flow::show_bubble`, `BubbleSource::Timer`) — "타이머 끝 / 25분 타이머가 끝났습니다 / [닫기]"
  ([1시간 뒤에] 없음). 발표 모드면 말풍선 없이 막대 색 점만. 알림 말풍선이 떠 있을 때 끝나면 타이머가 그 자리를 쓰고 알림은 미뤘다가 다시 띄운다.
  끝남 표시 탈출구: [닫기]·타이머 버튼·5분(래치 없음).
- **패널 위젯 칸**(작업 모드 칸 아래): 타이머 줄 "타이머" + [15분] [25분](기본, 강조색) [50분] / 진행 중 "타이머 · 남은 18분" + [일시정지] [취소] /
  일시정지 "타이머 일시정지 · 남은 18분" + [재개] [취소]. 메모 줄 "메모" + 입력 칸 + [저장](Enter 도 저장, Esc = 패널 닫기), 그 아래 안내
  "비밀번호나 키는 적지 마세요 — 메모는 암호화되지 않습니다"(두 줄까지 줄바꿈 — 잘리지 않음), 최근 메모 한 줄(발표 모드 "●●●").
- **입력 칸 = 시스템 EDIT**(한글 IME 는 시스템이 처리). 패널은 여전히 NOACTIVATE — **입력 칸을 누를 때만** 패널이 전경이 되고 초점을 받는다
  (`widgets_ui/note_edit.rs` 머리말). 타자 중(패널이 전경)에는 포인터가 밖이어도 자동으로 닫지 않는다. 저장하지 않은 글자는 패널을 닫을 때
  앱 메모리에만 남기고 다음에 열면 되돌린다. 발표 모드면 `EM_SETPASSWORDCHAR('●')`.
- **메모 본문이 가지 않는 곳**: events.log(`note-saved id=… chars=…` 만), `event_log`(쓰지 않음 — §4.5 어휘에 없음), IF-09 개요·진단·설정 응답,
  대시보드(다리가 `widgets.*` 를 모름 → `UNSUPPORTED_TYPE`). 시험 제어 `dump` 의 패널 창 텍스트는 최근 메모 본문을 "(메모 본문 — 기록 안 함)" 으로
  바꿔 적고, `widget req` 의 메모 명령은 명령 줄·응답 원문을 기록하지 않는다. 요약 내보내기(F-17)는 아직 없다(R6).

| 파일 | 역할 |
|---|---|
| `widgets_ui/mod.rs` | 상태(`WidgetUi`)·흐름: 시작 읽기·만료 확인·끝남 알림, 패널 버튼·Enter·시험 제어 → core `widgets::handler`, 분 경계 깨우기, 입력 칸 수명·가림 |
| `widgets_ui/model.rs` | 막대 ⑤ 글자(짧은 글자 포함)·패널 위젯 칸 글자·버튼·끝남 표시 기간(순수 — 단위 시험) |
| `widgets_ui/note_edit.rs` | 메모 입력 칸(시스템 EDIT 하위 클래스: Enter·Esc), 초점, 가림 문자 |
| `panel/model.rs`·`panel/mod.rs` | 위젯 칸 배치·적중·그리기, `WM_MOUSEACTIVATE`(입력 칸만 활성화)·`WM_CTLCOLOREDIT` |
| `notify/model.rs`·`notify/flow.rs` | `BubbleSource`(알림/타이머), 타이머 말풍선 문구·[닫기]만 |
| `bar/layout.rs`·`bar/mod.rs`·`bar/paint.rs` | ⑤ 자리, `arrange`(짧은 글자 대체), 자기 검사 `worst_timer_*` |

## 저장공간 — 엔진 연결·알림 (R3-T4 — F-03.x, IF-09 `storage.*`·`quarantine.*`·`cloud.*`, core `storage::job`)

- 엔진(`StorageService`)은 앱이 **하나만** 만든다(`app/storage.rs`). 안전 모드에서는 만들지 않는다. 상시 스레드 없음 — 스캔·실행은
  작업마다 스레드 1개, 시작 순서(원장 복구 → 원장 점검 → 클라우드 미측정 보충)도 그 일만 하는 스레드 1개, 24시간 점검·5분 재측정은
  주 창 0.5초 틱이 1분마다 메모리 비교로 묻고 때가 되면 그때만 스레드 1개.
- F-03.18 단일 잠금은 엔진 메모리에만 있다(끝·취소·프로세스 종료로 풀림 — 디스크 래치 없음). 잡혀 있으면 두 번째 시작은 `BUSY`.
- 대시보드 다리: `storage.status`·`storage.cancel` 은 화면 스레드에서 바로(메모리만), 그 밖은 대시보드 작업 스레드 — **UI 스레드에서
  스캔·실행 없음**. 실행·격리·비우기·온라인 전용은 페이지가 받은 미리보기 토큰으로만 시작한다(막대·패널·트레이·원격 길 없음).
- 알림 말풍선 2종(`ledger_mismatch` 원장 불일치·`quarantine_volume_detached` 보관함 드라이브 분리 — core `alerts::EventRuleKey`):
  [저장공간 열기](대시보드 `#storage`, 아무것도 고치지 않음) + [닫기](알림 행 `dismissed`). [1시간 뒤에] 없음(24시간 쿨다운 사건형).
- WinDirStat: 설치(App Paths)를 찾을 때만 `storage.status.windirstat_installed=true` — 번들하지 않는다.

| 인자 | 뜻 |
|---|---|
| `--storage-test-tree=<폴더>` | 시험 모드 — 규칙 루트를 그 폴더 아래 가짜 프로필로 주입(실제 `%TEMP%` 안이어야 함) |
| `--storage-test-cloud-root=<폴더>` | 주입 모드의 동기화 루트 하나(트리 안, OneDrive 개인 모양). 없으면 클라우드 루트 0개 |
| `--storage-cloud-test-folder=<폴더>` | AC-18(T-2) — 주입 모드에서 트리 밖이지만 온라인 전용을 써도 되는 폴더 하나 |
| `--storage-real-roots-readonly` | C-1 — 실제 경로 읽기 전용(스캔·미리보기만, 변경 명령은 OS 호출 전 `LOCAL_REFUSED`) |

시험 모드에서 위 둘(트리·C-1) 다 없으면 저장공간은 시작하지 않는다(`storage.status.available=false` + 이유). 시험 명령:
`storage check`(24시간 예약 점검을 지금 — 알림 행·말풍선 그대로), `storage status`, `dashboard open storage`,
`click alert 저장공간 열기`, `bubble optimize`(말풍선 링크와 같은 경로).

## 실행 (시험 모드)

```powershell
$env:PCDECK_HOME = "$env:TEMP\pcdeck-t3-home"   # 운영 폴더·~/.claude 와 겹치면 시작 거부(core home)
.\target\debug\pcdeck.exe --test-mode --test-harness --fake-data   # --fake-data 를 빼면 실제 수집기
# 끄기: Set-Content "$env:PCDECK_HOME\control\quit.txt" quit
```

| 인자 | 뜻 |
|---|---|
| `--test-mode` | 시험 모드 (`PCDECK_HOME` 필수) |
| `--test-harness` | `clicks.log` (막대가 받은 마우스 버튼마다 한 줄) |
| `--fake-data[=…]` | 가짜 공급원 |
| `--test-wide-window` | 음성 대조군 — 창이 보이는 알약보다 크고 영역이 없다 → 자기 검사가 잡아 막대를 숨겨야 한다 |
| `--no-hotkeys` | 전역 단축키 등록 안 함 |
| `--test-crash` | AC-04 시험 전용 — 시작 1초 뒤 정상 종료 경로 없이 끝남(종료 코드 86, 실행 중 표식 남김) |

시험 모드 제어 파일 `control\command.txt`(줄마다 명령)는 `src/harness.rs` 머리말 참고(`dpi 144`, `panel open`, `set key=value`,
`dump`, `fgoverride <hwnd>` 등). 운영 모드에는 events.log·제어 파일이 없다.

작업 모드 시험 명령 (R2-T3a — 실제 마우스를 쓰지 않는다):

| 명령 | 뜻 |
|---|---|
| `mode req <IF-09 요청 JSON 한 줄>` | 대시보드의 동작 명령과 **같은 입구**(`links::mode_request`)로 보낸다. 응답은 events.log `mode-reply id=… cmd=… json=…` |
| `mode revert` | 트레이 "모드 되돌리기" 와 같은 동작 |
| `mode crashat <엔진 경계>`·`mode crashat off` | 엔진이 그 경계(예: `AfterActionRecorded(1)`)에 닿으면 이 프로세스가 종료 코드 87 로 스스로 끝난다(AC-08, 다른 프로세스를 끊지 않음) |
| `mode dump` | 화면 쪽 모드 상태 한 줄(`dump modes …`) |
| `click <panel\|preview\|bubble\|alert> <버튼 글자>` | 그 창의 그 버튼 가운데에 `WM_LBUTTONUP` 을 **게시**한다 — 창 프로시저의 적중 판정·동작이 사람이 누를 때와 같은 길. `alert` = 알림 말풍선(예: `click alert 일괄 최적화 열기`) |
| `optimize open` | 압박 알림 [일괄 최적화 열기] 와 같은 동작(패널 + 미리보기 카드, 실행 없음) |
| `optimize req <IF-09 요청 JSON 한 줄>` | `optimize.preview`·`heavy_list`·`heavy_save`·`protected_list`·`runs`·`baseline_info`·`baseline_preview` 만. **실행·기준 저장 명령은 거부**(실행은 `click preview ① 실행` 처럼 카드 버튼으로만). 응답은 `optimize-reply id=… cmd=… json=…` |
| `optimize dump` | 일괄 최적화 카드 상태 한 줄 (`mode dump` 에도 `dump optimize …`) + `optimize-targets [글자]@왼,위,오른,아래 …` = 카드의 버튼·누를 수 있는 앱 줄의 화면 좌표(물리 px, 꺼진 버튼은 `(off)`) |
| `click preview <앱 줄 글자 일부>` | 기준 상태 미리보기의 앱 줄을 누른다(그 글자가 든 첫 줄 — 예: `click preview notepad.exe`, R-048) |
| `bubble optimize` | 알림 말풍선의 [일괄 최적화 열기] 와 같은 동작(`WM_APP_BUBBLE` 처리 경로) |
| `widget req <IF-09 요청 JSON 한 줄>` | R2b — `widgets.timer.get/start/pause/resume/cancel`·`widgets.notes.list/save`. 패널 버튼과 같은 입구(`widgets_ui::run`). 응답: 타이머 `widget-reply id=… cmd=… json=…`, 메모는 `widget-reply … ok notes=N` / `saved id=… chars=…`(본문 없음, 명령 줄도 원문 대신 가림) |
| `widget check` | 분 경계 깨우기와 같은 동작(만료 확인·다시 그리기·다시 걸기) |
| `widget dump` | `dump widgets …`(타이머·끝남 표시·다음 깨우기·최근 메모 id·글자 수) + `dump note-edit hwnd=… hwnd_dec=… password_char=… text_chars=…` (`dump` 에도 포함) |
| `click panel 15분\|25분\|50분\|일시정지\|재개\|취소\|저장` | 패널 위젯 버튼 (메모 글자는 명령으로 넣지 않는다 — 시험은 입력 칸 창에 `WM_CHAR` 를 게시) |

R2b 실앱 시험(저장소 루트에서, 준비 `cargo build --release -p pcdeck`; 실행 파일은 `--exe <경로>` 또는 `PCDECK_EXE`):
`python -I -X utf8 tests/r2b/ac50_timer.py`(AC-50 — 패널 [25분] → 종료 → DB 시각 12분 앞당김 → "남은 13분" + 분 경계에서만 다시 그리기 →
종료 시각 지남 → 만료 1회·말풍선 → 두 번째 재시작 0회 → 발표 모드 색 점, `--skip-redraw` 로 1분 대기 생략) ·
`python -I -X utf8 tests/r2b/ac51_note.py`(AC-51 — 카나리 메모가 `widget_notes` 에만, events.log·대시보드 응답·DOM·시험 홈 전체 파일 0건, 안내 문구,
발표 모드 가림, 닫은 뒤 클릭 통과. `--real-mouse [--ime]` = 실제 마우스·키보드·한글 IME, 패널이 전경이 아니면 타자를 보내지 않고 멈춤) ·
`python -I -X utf8 tests/r2b/mem_r2b.py`(상주 메모리 1회, 대시보드 닫음).

실앱 시험 스크립트: `tests/r2/`(대시보드 작업 모드 탭 DOM 시험 AC-46·AC-09·대시보드 적용/되돌리기, 막대·패널 흐름 AC-06·08·10),
`tests/r2c/ux1_card.py`(UX-1), `tests/r2c/t3a_optimize.py`(일괄 최적화 패널 흐름 — 저장소 루트에서
`python -I -X utf8 tests/r2c/t3a_optimize.py`, 준비: `cargo build --release -p pcdeck` + `cargo test -p pcdeck-core --no-run`).

## 아직 없는 것 (다른 회차)

알림 음소거(`muted_until_ms`) · Claude 자리(R4) · 고대비 모드 시스템 색 · 띠 모양(F-14) ·
대시보드 메모 화면(R2b 에서 두지 않음 — 패널 최근 메모 1개만, 지난 메모 목록·지우기 없음) · 음악 위젯(R7).
