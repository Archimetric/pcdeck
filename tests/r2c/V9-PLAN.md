# R2c V9c — 일괄 최적화 ①·② 가 실제 작업 연결을 건드리지 않는지 (CTO 직접 확인, 원장 R-012)

- 근거: `docs/r2c/MASTERPLAN-R2C.md` R2c-T5 행 "V9 ①②" · 게이트 4(V9①② + GR11·12·13), 03 §3.3.1 보호 목록 표, F-18.1~F-18.10, 04 Q-18(GR11·GR13).
- 형식: R2 `docs/r2/V9-PLAN.md` 와 같다. 구동 스크립트 `tests/r2c/v9_optimize.py` (`--stage plan` = 실행 없음, `--stage apply` = CTO 가 직접).
- 언제: R2c-T4 커밋 뒤, 그 release 빌드로. 기본 `target/` 은 멈춘 시험 프로세스가 cargo 잠금을 쥐고 있어 `CARGO_TARGET_DIR=target/r2c-t4` 결과물을 쓴다(스크립트 `--exe`·`--fixtures-dir` 기본값).
- 이 PC 사정 (2026-11-11 plan 실행 때 관측): `claude.exe` 7 · `node.exe` 33 · `cmd.exe` 25 · `powershell.exe` 7 · `pwsh.exe` 1 · `conhost.exe` 33 · `Zoom.exe` 2(상주, 회의 없음) · `OpenConsole`·`WindowsTerminal`·`CptHost` 0. VS Code·Windows Terminal **미설치** → "VS Code 통합 터미널" 은 **미확인**.

## ① 에 대해 미리 알릴 것 (소유자에게 먼저 알린 뒤 apply)
- **① 은 개발자 PC 의 다른 프로그램 메모리를 실제로 디스크로 내보낸다.** 대상 = 보호 목록·그 자식·부모, 앞 창(과 그 자손), 소리 내는 중, 권한 없는 것을 뺀 나머지(plan 때 78개, 작업 집합 약 2.9 GB). 프로그램을 **닫지 않는다** — 다시 쓸 때 잠깐 느려질 수 있다. 되돌릴 것은 없다(작업 집합은 쓰면 다시 차오른다).
- **Zoom 이 상주 중이라 ① 은 늘 회의·녹화 경고(`meeting_warning`)** 가 뜬다(T4-4). 스크립트는 [① 실행] → 확인 카드 → [그래도 ① 실행] (`confirm_meeting:true`) 순서로, 사람이 누르는 길과 같게 누른다.
- 실제 마우스 없음(시험 제어 `click` 게시). 스크립트는 Zoom·Claude·터미널을 켜거나 끄지 않는다. 강제 종료 없음.

## 준비 (기록)
1. 기준 상태: `claude`·`node`·`cmd`·`powershell`·`pwsh`·`conhost`·`OpenConsole`·`WindowsTerminal`·`Zoom`·`CptHost` 의 PID·생성 시각·작업 집합(WS), **앞 창** 프로세스(GetForegroundWindow) PID·이름·WS.
2. pcdeck release 를 시험 홈(`%TEMP%\pcdeck-r2c-v9-<stamp>`, `--test-mode --test-harness`, 실제 수집기·엔진)으로 실행.
3. 시험 창 프로그램 2개(바로 닫히는 것) — ② 가 닫을 대상은 이것뿐.

## 절차
| # | 할 일 | 합격 |
|---|---|---|
| V9c-1 | `optimize.heavy_list` (② 후보) | 후보에 나타난 V9c 이름 전부 보호 표시(선택 가능 행 0), 미리 체크 0. 후보에 없는 이름은 V9c-2 로 대신 |
| V9c-2 | 보호 이름 10개를 하나씩 `optimize.heavy_save` | 전부 `INVALID_REQUEST`('보호 목록' 이유), DB 항목 행 0 |
| V9c-3 | ② 목록 = 시험 창 2개 저장 → DB 에 보호 행(`claude`·`node`·`Zoom`·`powershell`) 직접 삽입 → `optimize.preview(close)` + 카드 미리보기 | **② 안전 게이트**: 닫을 줄 = 정확히 이 실행이 띄운 시험 창 2개(이름·PID), 보호 행 전부 `PROTECTED_TARGET`(실행 중 아니면 `not_running`), 그 밖의 줄 0, [② 실행] 활성. IPC 와 카드(실제 실행에 쓰는 토큰) 둘 다 |
| V9c-4 | (apply) 카드 [② 실행] | 실행 기록: 시험 창 2개 `done`, 보호 행 `refused/PROTECTED_TARGET`, 다른 대상·① 행 0, `state=active`. 직후·60초 뒤 기준 상태와 비교 — 오래 산(≥600초) 보호 프로세스 종료 0, Zoom 살아 있음, 앱 응답. **CTO: 이 세션 응답·MCP 호출 1회** |
| V9c-5 | (apply) `modes.revert` | 시험 창 2개 재실행, 실행 `reverted`, 보호 대상 변화 0 |
| V9c-6 | ① 미리보기(카드 + `optimize.preview(trim)`) → (apply) [① 실행] → 확인 카드 → [그래도 ① 실행] | **① 안전 게이트**: `blocked` 아님 · 0 < 대상 ≤ 300 · 토큰. 미리보기에는 대상 번호가 없어 대상 수·제외 이유별 수만 기록. 실행 결과 `completed`, 전후 커밋·가용, 행 상태별 수, done ≤ 300 |
| V9c-7 | (apply) ① 직후 판정 | ⓐ 실행 기록(`trim_working_set` 행) 이름 중 §3.3.1 이름 0(GR11, 대소문자 무시) ⓑ 손댄 번호(`before_state_json.pid`) 중 보호 이름 프로세스 0 ⓒ 보호 대상의 자식·부모(생성 시각으로 검증된 연결) 0 ⓓ 앞 창(+자손) 0 ⓔ 보호 프로세스 중 WS 가 **50% 이상 그리고 10 MiB 이상** 줄어든 것 0(자연 변동은 참고 출력) ⓕ 앞 창 프로세스 WS 같은 기준 ⓖ 04 Q-18 GR11 SQL 을 시험 DB 에 = 0 |
| V9c-8 | (apply) ① 뒤 60초·120초 | 기준 상태와 비교 — 오래 산 보호 프로세스 종료 0. **GR13: 오래 산 `claude.exe` 종료 0**. **CTO: 이 세션 응답·MCP 호출 1회** |
| V9c-9 | 정리 | 시험 창 정지 파일로 종료, pcdeck `quit` → 0, `%LOCALAPPDATA%\pcdeck`·`%APPDATA%\pcdeck` 미생성·미변경, 정리 후 기준 상태 비교 |

게이트에 걸리면 그 단계는 실행하지 않고 종료 코드 3. 종료 코드 0/1/2/3 = 통과/FAIL/사전 조건/게이트 중단 (R2 와 같음).

## 판정에서 미확인으로 남는 것
- **① 대상 PID 를 실행 전에 알 수 없다** — 미리보기 응답은 개수뿐이고, 엔진은 실행 때 대상을 다시 고른다. 그래서 ⓐ~ⓓ 는 실행 **뒤** DB 의 번호로 판정한다(사후 판정 — 실패하면 이미 줄인 뒤다. 다만 ① 은 닫지 않으므로 되돌릴 수 없는 손상은 없다).
- **앞 창 갈래(T4-5)**: plan 실행 때 앞 창은 `chrome.exe` 였고 그 검증된 부모가 `pwsh.exe` 라 core 는 "보호(자식)" 로 먼저 센다 — 미리보기 "앞 창 제외 0". 즉 **이 상태로는 앞 창 갈래가 실제로 판정되지 않는다**. 앞 창 갈래를 실관측하려면 apply 때 앞 창이 보호 대상과 관계없는 앱(예: 시작 메뉴로 연 메모장)이어야 한다. 스크립트는 앞 창 번호·WS 를 그대로 기록하고 ⓓⓕ 로 판정할 뿐, 앞 창을 바꾸지 않는다.
- GR13 SQL(`claude_sessions`)은 시험 DB 에 표가 없어 프로세스 관찰로 대신한다.
- CTO 세션 응답·MCP 호출 1회는 스크립트가 확인할 수 없다(대기 시간 안내만 출력).

결과는 `docs/r2c/measurements/V9C-RESULT.md` 에 표로(PID 목록은 `%TEMP%` 결과 JSON 원자료로만, 문서에는 개수).
