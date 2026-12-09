# tests/r2 — 작업 모드 실앱 시험 도구 (R2)

Python 표준 라이브러리만 쓴다. 64비트 Windows 전용. 저장소 루트에서 `python -I tests/r2/<스크립트>.py` 로 실행한다
(`-I` 그대로 — 각 스크립트가 파일 위치에서 계산한 저장소 루트 하나만 `sys.path` 에 넣는다, `tests/harness/README.md` 와 같은 방식).

준비: `cargo build --release -p pcdeck`(실앱) + `cargo test -p pcdeck-core --no-run`(시험 창 프로그램 원본 `target/debug/deps/modes_real-*.exe`).

| 스크립트 | 무엇을 | 대상 |
|---|---|---|
| `ac_modes_dash.py` | 대시보드 작업 모드 탭 DOM: AC-46(미리 체크 없음·닫기 경고·보호 후보 제외·시작용 제안), AC-09(보호 항목 저장 거부·DB 행 0), 발표 모드 가림, 사용자 보호 목록, 다리 규칙(토큰 없는 적용·자동 적용·카운트다운 취소 거부), 전원 계획 칸 | 적용하지 않음(저장·미리보기·지우기만) |
| `t3a_drive.py [main\|crash\|trigger\|all]` | 막대·패널·트레이 흐름: AC-06(확인 창 → 거부·직접 확인), 되돌리기 요약·[다시 실행], AC-08(엔진 경계 중단 → 재시작 → 복구), AC-10(지정 프로그램 시작 트리거·카운트다운 [취소]·자동 적용·종료 시 해제) | 이 스크립트가 띄운 시험 창 프로그램만 |
| `t3c_dash_apply.py [--only main\|safe]` | 대시보드 미리보기 → [적용] → 막대·패널 갱신 → 기록의 [되돌리기]·[다시 실행], 적용 중 조회 응답 시간(페이지 안에서 연달아 잰 `modes.runs` 왕복), 전원 계획 목록, 안전 모드에서 대시보드 모드 명령 거부 | 이 스크립트가 띄운 시험 창 프로그램만 |
| `ac55_protect.py` | AC-55 작업 모드 편집·적용 부분: 03 §3.3.1 표의 **모든 ⓐ 이름** + 마이크 캡처를 연 이름 모를 더미 + claude→node·이름 모를 자식·부모·IDE→터미널 더미(33개, `protect.rs` 의 `dummy_entry` 를 파이썬이 띄움)를 띄운 채 편집 후보·편집 화면 DOM·`modes.save` 거부·DB 직접 삽입 → `PROTECTED_TARGET` 을 본다 | 더미(`protect-*.exe` 사본)뿐. 이 PC 에서 진짜 돌고 있는 보호 이름은 **미리보기만**(적용 안 함). 더미는 후보 상위 50 에 들도록 커밋만 잡는다(`PCDECK_PROTECT_BALLAST_MIB`) |
| `ac56_forced_kill.py [--skip-live]` | AC-56: 소스 금지 호출 검색 + 음성 대조군(복사본에 1건 주입) + 빌드 결과물 바이트 검색 + 실앱(닫기를 무시하는·저장을 묻는·창 없는 시험 창 프로그램이 `close_timeout_ms` 뒤에도 살아 있음·`refused` 이유·막대 "직접 확인") | 정적 부분은 복사본만, 실앱은 시험 창 프로그램만 |
| `crash_matrix.py [--only 지점,…] [--skip-ac07]` | §8.4 모드 엔진 경계 중단의 **실앱 판**(`mode crashat <지점>` — pcdeck 가 스스로 종료 코드 87): 적용 8곳·되돌리기 7곳 → 재시작 → 복구 → 되돌리기 → 반쯤 적용 0 · 프로그램 1개씩. + AC-07(되돌리기 연달아·동시 두 번) | 시험 창 프로그램만 |
| `f0210_record.py` | F-02.10 `mode_runs` 전후 커밋·가용 + 닫기 확보량 + E2 용 `resource_samples.active_run_id`(표본 간격 10초) | 시험 창 프로그램만 |
| `run_mem_r2.py standard\|postuse <라벨> --out-dir …` | 상주 메모리(10분 유휴 → 대시보드 작업 모드 탭 30초 → 닫고 5분 뒤) / 모드 1회 적용·되돌린 뒤 유휴. 하네스 `memmeter` 사용 | `postuse` 는 시험 창 프로그램만 |
| `neg_mutations.py <scratch> [clean\|eng1\|eng2\|prot1\|prot2\|prot3]` | 반증의 음성 대조군: 복사본의 엔진·보호 코드를 일부러 망가뜨리면 `modes_engine`·`protect` 시험이 실패하는가 (별도 target 폴더, 저장소 파일 불변) | 복사본만 |
| `v9_live.py [--stage plan\|apply] [--start-zoom] [--self-test]` | V9(`docs/r2/V9-PLAN.md`) 구동 — **이 PC 에서 실제로 돌고 있는** `claude`·`node`·`cmd`·`powershell`·`pwsh`·`Zoom`(+`CptHost`) 이 후보에 섞이는 상황: 기준 상태(이름별 PID+생성 시각, 결과 JSON 에만) → V9-1 후보·V9-2 직접 추가/`modes.save` 거부 → V9-3 시험 창 2개만의 [수업] 미리보기 → V9-4 DB 에 보호 이름 행 직접 삽입. `plan`(기본) = 미리보기까지, **적용 없음**. `apply` = **안전 게이트**(미리보기 실행 대상이 정확히 이 실행의 시험 창 2개(이름·PID), 보호 행은 전부 보호/거부)를 통과할 때만 `modes.apply` → V9-5(직후·60초 뒤 기준 상태 비교)·V9-6(되돌리기)·V9-7(정리·운영 폴더 미생성). 게이트 중단 = 종료 코드 3. `--self-test` = 게이트·비교 논리 단위 확인(앱 없음) | 시험 창 프로그램 2개뿐. 진짜 프로세스는 읽기만(`tasklist`·생성 시각). `--start-zoom` 으로 띄운 Zoom 은 끝내지 않는다 |
| `common.py` | 시험 창 프로그램(`Fixtures`)·미리보기 대상 확인(`targets_are_fixtures`)·대시보드 eval 다리(`Dash`)·IF-09 제어 명령(`ModeReq`)·결과(`Checks`) | — |

안전 장치(모든 스크립트):
- 시험 홈·시험 창 사본·결과 파일은 `%TEMP%` 아래(`pcdeck-r1t6\…`, `pcdeck-r2-…`). 운영 데이터 폴더·`~/.claude` 를 쓰지 않는다.
- 모드를 적용하기 전에 미리보기 대상이 **전부 그 스크립트가 띄운 시험 창 프로그램**(`pcdeck-fixture-*.exe`, 실행마다 유일한 이름)이고
  번호가 띄운 번호인지 확인한다. 아니면 적용하지 않고 멈춘다.
- 실제 마우스를 쓰지 않는다(막대·패널·말풍선은 `click …` 게시, 대시보드는 `dashboard eval`). 강제 종료하지 않는다 — 시험 창은
  정지 파일로 스스로 끝나고(60초 상한), pcdeck 는 `quit` 로 끝난다.

준비(R2-T4 스크립트 추가분): `ac55_protect.py` 는 `cargo test -p pcdeck-core --no-run`(더미 원본 `target/debug/deps/protect-*.exe`)도 필요하다.
`neg_mutations.py` 는 복사본을 `target/r1t6-neg`(gitignore)로 빌드하므로 처음에는 오래 걸린다. 복사는 수정 시각을 지금으로 한다(원래 시각을 보존하면
cargo 가 앞 변형이 남긴 산출물을 최신으로 여겨 다시 빌드하지 않는다 — R2-T4 에서 확인한 함정).

원본: R2-T3b(`ac_modes_dash.py`)·R2-T3a(`t3a_drive.py`) 실행자의 임시 스크립트. R2-T3c 에서 저장소로 옮기며 개인 경로를 없애고 T3c 동작에 맞췄다.
