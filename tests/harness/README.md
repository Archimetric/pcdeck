# tests/harness — 정식 시험 도구 (측정 하네스)

R0 의 `spikes/harness` 를 R2-T0 에서 정식 시험 도구로 옮긴 사본이다(원본 `spikes/harness` 는 R0 기록이라 그대로 둔다).
R0 때 쓴 문장(실행 결과 날짜·공식 문서 대조 등)은 기록이므로 고치지 않았고, R2-T0 에서 바뀐 곳은 아래 "R2-T0 에서 고친 것"에 모았다.
Python 표준 라이브러리만 쓴다(`ctypes`, `tkinter`). pip 설치 없음. 64비트 Windows 전용.

## 실행 방법 (`python -I`)

CLI(`memmeter.py`·`clicktest.py`·`isolation_check.py`·`selftest.py`)는 저장소 루트에서 **스크립트로 직접** 실행한다:

```powershell
python -I tests/harness/memmeter.py --pid 1234 --label run1 ...
python -I tests/harness/clicktest.py --target-title "pcdeck" --label r2 --dry-run
python -I tests/harness/selftest.py --windows
```

- `-I`(격리 모드)는 현재 폴더·스크립트 폴더·사용자 사이트 패키지·`PYTHON*` 환경 변수를 `sys.path`/동작에서 뺀다. 시험 도구가
  우연히 놓인 `json.py` 같은 파일을 읽지 않게 하는 것이 목적이라 **끄지 않는다**.
- 예전(R0·R1)에는 하네스 파일들이 서로 `import memsample` 처럼 같은 폴더를 가정해서 `-I` 에서 `ModuleNotFoundError` 가 났다.
  이제 하네스는 패키지(`tests.harness`)이고, 진입 스크립트 맨 위 두 줄이 **그 파일 위치에서 계산한 저장소 루트 하나만** `sys.path`
  맨 앞에 넣는다(cwd 가 아니라 파일 위치 기준 — `-I` 의 취지를 지킨다). 옛 `tests/r1/harness_cli.py` 우회는 필요 없다.
- 선택한 이유: ① 형제 파일마다 경로를 넣는 방식(예전 `harness_cli.py` 의 `sys.path.insert(스크립트 폴더)`)은 하네스의 흔한 이름
  (`winproc`, `clickplan` …)을 전역 모듈로 만들어 충돌 여지가 있다 ② 패키지 + 루트 하나는 노출되는 이름이 `tests` 하나다.
  `tests/__init__.py` 를 둔 이유는 site-packages 에 다른 `tests` 패키지가 있어도 우리 것이 이기게 하려는 것(정식 패키지가 네임스페이스보다 우선).
  selftest 가 "루트 최상위 이름이 표준 라이브러리 모듈과 겹치지 않음"을 확인한다.
- `python -I -m tests.harness.memmeter` 는 **안 된다**(`-I` 가 cwd 를 빼서 `tests` 를 못 찾는다 — selftest 가 이유를 음성 대조군으로 확인).
  `-I` 없이 `python -m tests.harness.memmeter` 는 저장소 루트에서 된다.
- 다른 파이썬 코드에서는 `from tests.harness import memmeter, winproc …` 로 쓴다(`tests/r1/winlib.py` 가 저장소 루트를 경로에 넣는다).

## R2-T0 에서 고친 것

| # | 결함 (출처) | 고친 방법 | 회귀 시험 (`selftest_r2t0.py`) |
|---|---|---|---|
| 1 | `-I` 직접 실행 시 형제 import 깨짐 (R1 결함 4) | 패키지화 + 진입 스크립트가 저장소 루트만 경로에 추가 (위 "실행 방법") | `-I` 로 CLI 3종 `--help` 성공(cwd 저장소 밖), 형제 import 가 깨지는 음성 대조군 |
| 2 | `memmeter` 닫기 직후 `usable=false` (R1 결함 5) | 읽기에 실패한 프로세스가 **종료됐는지** `WaitForSingleObject` 로 확인(최대 0.3초, 표본당 1회) → `exited` 로 분류. 종료된 프로세스(`exited`)·사라진 프로세스(`gone`)가 있는 표본은 **부분 표본**(`complete=0`). 유휴·재측정 값은 단계 마지막 표본이 부분이면 같은 단계의 직전 **완전한 표본**으로 대신하고(이벤트에 기록, 요약 `marks_substituted`), 마지막 60초 통계·열림 최대도 완전한 표본만 쓴다. `usable` = 판정 표본(유휴·재측정)이 완전할 때 | 모의 표본(종료 확인 O/X 대조), 실제 OS 의 "끝났지만 핸들이 남은 프로세스"(`partial` → `exited`), R1 재현 요약 |
| 3 | `clicktest` 시험 창이 다른 창에 가림 (R0 이상값 1) | 시험 창을 만든 직후 **일반 창들의 맨 위로**(TOPMOST→NOTOPMOST, 포커스 안 뺏음, 항상-위 아님 구조 유지). 입력 전 `WindowFromPoint` 로 모든 지점 점검 → 제3의 창이 가리면 다시 올려 본 뒤에도 가리면 **입력 없이 INCONCLUSIVE**(종료 코드 3, 사유에 가린 창 클래스). 가린 창이 대상 막대 자신이면 진짜 결함 후보라 시험 계속. 시험 도중 가림이 생겨 FAIL 이면 INCONCLUSIVE 로 낮춤 | 순수 판정 6건, `--windows`: 일반 창 가림→해소, 최상위 창 가림→INCONCLUSIVE+입력 0 (`SendInput` 모의가 호출되면 실패) |
| 4 | 대상이 화면 폭 전체일 때 시험 창이 화면을 벗어남 (R0 이상값 1) | 시험 창·투명 창을 가상 화면 안으로 자르고(`test_window_rect(…, vscreen=)`), 클릭 지점은 대상의 **보이는 부분**에서 고름(`visible_part`). 화면 밖 지점은 `validate_plan` 이 문제로 보고 | 단일·음수 원점 2모니터·화면보다 넓은 띠 4종 + 예전 방식의 음성 대조군, `--windows` 전체 폭 띠 |
| 5 | 시험 제어 명령 두 개가 한 틱에 겹쳐 앞의 것이 사라짐 (R1 관찰 6) | `appctl.py`: 앱은 `command.txt` 를 **500 ms 틱마다 한 번** 읽으므로 하네스가 직전 쓰기와 **0.7초** 이상 띄운다(`CommandPacer`, 앱은 안 고침). `tests/r1/winlib.py` 의 `App.command` 가 이걸 쓴다 | 모의 시계로 간격·충분히 지난 뒤 무대기·간격 없는 음성 대조군 |

찾지 못한/남은 것: 종료 경합(실제 웹뷰가 닫히는 순간)을 단일 파이썬 자식으로는 재현하지 못했다(자식은 목록에서 즉시 사라진다). 대신 같은 상태의 끝점
(끝났지만 핸들이 남은 프로세스 — 읽기가 `partial` 로 실패)을 실제 OS 호출로 재현해 시험한다. 실제 R1 앱 닫기 경합은 R2-T4 의 실측에서 `exited` 표본 수로 드러난다.
근거 문서: `docs/plan/03-features.md` §6.4(측정 정의) · §8.2(시험 격리) · §8.3 S-1·S-2 · §8.5(누출 검사).

## 먼저: 시험 격리 (PCDECK_HOME)

모든 CLI(`memmeter.py`, `clicktest.py`)는 **`PCDECK_HOME` 이 없으면 시작을 거부**한다(종료 코드 2). 거부 메시지에 나가는 길이 들어 있다.

```powershell
$env:PCDECK_HOME = "$env:TEMP\pcdeck-test-home"     # PowerShell
set PCDECK_HOME=%TEMP%\pcdeck-test-home              # cmd
```

운영 데이터 폴더(`%LOCALAPPDATA%\pcdeck`, `%APPDATA%\pcdeck`)·`~/.claude` 하위·사용자 홈 자체는 PCDECK_HOME 으로 쓸 수 없다.
실행 전후로 `isolation_check.py` 가 자동으로 돈다(아래 "격리 검사"). 위반이면 종료 코드 4.

## memmeter.py — S-1 메모리 측정

```powershell
python -I tests/harness/memmeter.py --name pcdeck-skeleton.exe --label tauri-1            # 전체 시나리오(약 16분)
python -I tests/harness/memmeter.py --pid 1234 --idle-seconds 5 --dashboard none --wait-start 0   # 빠른 확인
```

시나리오(03 §6.4): 대상이 뜰 때까지 대기 → **10분 유휴** → (대시보드 열기 신호 → 닫기 신호) → **5분 뒤 재측정**.
대시보드 신호 `--dashboard`:

| 값 | 동작 |
|---|---|
| `auto` (기본) | `$PCDECK_HOME/control/dashboard.txt` 에 `open` / `close` 를 원자적으로(임시 파일 → 교체) 쓴다. **스켈레톤이 이 파일을 감시해 대시보드 창을 열고 닫는다** — R0-T3 스켈레톤 규약 |
| `manual` | 콘솔에서 사람이 열고 닫고 Enter |
| `none` | 대시보드 단계 생략 |

출력(`--out-dir`, 기본 `$PCDECK_HOME/measurements`):
`memmeter-<label>-<시각>.csv`(합계, 표본마다 1줄) · `…-procs.csv`(프로세스별) · `…-summary.json`(요약, MiB·GB 병기 + 판정).
프로세스별 CSV 에는 PID·실행 파일 이름이 들어가므로 `docs/r0/measurements/raw/`(gitignore)에 두고, 요약 JSON 만 커밋 후보다.
요약 JSON 에는 호스트 이름·사용자 경로를 넣지 않는다.

### 수치 정의 (README 가 아니라 정의가 SSOT — 04 §3.2 · 03 §6.4)

| 수치 | 정의 | 구현 |
|---|---|---|
| **M** | 대상 프로세스 트리(자식·손자 포함) 전체의 **Private Working Set 합** | `QueryWorkingSet` 의 `PSAPI_WORKING_SET_BLOCK.Shared == 0` 인 페이지 수 × 4096 바이트를 프로세스별로 구해 합산 |
| Private Bytes | 트리 전체 `PrivateUsage`(커밋 차지) 합 | `GetProcessMemoryInfo` + `PROCESS_MEMORY_COUNTERS_EX` |
| WS | 공유분 포함 작업 집합 합 (참고) | 같은 호출의 `WorkingSetSize` |
| 유휴 값 `m_idle` | 유휴 단계 **마지막 표본**(= idle-seconds 시각). 마지막 60초 중앙값·최댓값도 요약에 병기 | `memsummary.py` |
| 닫은 뒤 값 | 닫기 신호 후 after-close-seconds 시각의 마지막 표본 | 〃 |
| GB | **2^30 바이트(GiB)** 기준. 작업 관리자의 GB 와 같다. 판정은 MiB 로 한다 | 〃 |

판정(03 §6.4 / 04 §5.1): `M ≤ 0.7×B` 합격(B=100 MiB 면 **70 MiB = 0.07 GB**), `0.7B < M ≤ B` 회색(제품 소유자 결재), `M > B` 불합격.
함께 보는 값: Private Bytes ≤ 200 MiB, 닫은 뒤 합계 ≤ 닫기 전 + 20 MiB. 재부팅 직후 3회 **모두**라는 조건은 실행자가 3회 돌려 세 요약을 비교한다.

### 프로세스 트리 추적

- 대상 = `--pid` 하나 또는 `--name`(그 이름의 모든 프로세스). `--name` 은 하네스 자신을 제외한다.
- `CreateToolhelp32Snapshot` 의 부모 PID 로 자식·손자를 찾는다. **PID 재사용 방어**: 자식 생성 시각이 부모보다 이르면 부모 관계를 버린다.
- **루트가 먼저 죽어도** 한 번 트리에 들어온 프로세스는 같은 PID·같은 생성 시각이면 계속 합산한다(고아). 루트 PID 를 다른 프로세스가 재사용하면 루트로 치지 않는다.
- 측정 도중 사라진 프로세스는 `gone` 으로 세고 합계에서 뺀다. 트리가 30초 넘게 비면 중단(종료 코드 3) 후 지금까지의 요약을 쓴다.
- 살아 있는 프로세스의 Private WS 를 못 읽으면(권한) 그 표본에 `incomplete=1` — 합계가 작게 나온 것이므로 판정에 쓰지 않는다. 판정 표본(유휴·재측정)이
  끝내 완전하지 않으면 `verdict.usable=false`.
- 읽기에 실패했지만 **종료가 확인된** 프로세스는 `exited`(R2-T0): 합계에서 빼고, 그 표본은 부분 표본(`complete=0`)이 된다. 부분 표본은 판정에 쓰지 않고
  같은 단계의 직전 완전 표본으로 대신한다. CSV 에 `exited`·`complete` 열이 더해졌다(맨 끝).

## clicktest.py — S-2 클릭 통과 시험

```powershell
python -I tests/harness/clicktest.py --target-title "pcdeck" --label tauri-1 --probe-inside     # 실제 마우스가 움직인다!
python -I tests/harness/clicktest.py --target-rect 100,0,500,28 --dry-run                       # 좌표 계획만, 입력·창 없음
```

1. 대상 창의 사각형을 읽는다(`GetWindowRect`, right/bottom 배타적). 제목이 둘 이상이면 후보를 나열하고 거부.
2. 막대 **바로 아래**(사각형 바깥 첫 픽셀 행부터)에 시험 창을 놓고(R2-T0: 화면 안으로 잘림, 만든 직후 일반 창들의 맨 위로 올림), 막대 폭 안쪽 80% 구간(화면 밖으로
   나간 막대는 보이는 부분)의 10개 x, **바깥 1·2·3 픽셀**(`y = bottom + k - 1`)을 돌아가며 `SendInput` 으로 실제 클릭한다.
   클릭 전에 `WindowFromPoint` 사전 점검 — 시험 창을 가린 제3의 창이 있으면 입력 없이 `INCONCLUSIVE`(코드 3).
3. **정상 시험 판정**: 시험 창 수신 10/10 **그리고** 막대가 받은 클릭 0. 스크린샷으로는 판정하지 않는다.
4. **대조군(`--mode control`/`both`)**: 시험이 직접 넓은 투명 창(topmost, alpha 0.01)을 시험 창 위에 겹쳐 같은 시험을 한 번 더 한다. 판정기가 `FAIL`(시험 창이 클릭을 못 받음)을 내고 투명 창이 10/10 을 받아야 **대조군 통과**. 이게 안 되면 시험 자체가 무력하다는 뜻이다.
5. 실행 전 `마우스가 움직입니다 — 5초 뒤 시작` 경고(최소 3초) + 카운트다운, 끝나면 **커서 원위치 복원**(Ctrl+C·오류 포함). 도중에 사용자가 마우스를 움직여 커서가 목표 좌표로 안 가면 중단(코드 5).

막대 스켈레톤 규약(R0-T3 에 전달): **시작할 때 `$PCDECK_HOME/clicks.log` 를 만들고, 마우스 버튼을 받을 때마다 한 줄 추가.** 하네스는 줄 수 증가분만 센다(내용은 보지 않는다). 파일이 없으면 `INCONCLUSIVE`(코드 3); `--allow-no-target-log` 로 시험 창 수신만 보고 통과시킬 수 있으나 권장하지 않는다. `--probe-inside` 는 막대 안쪽을 1회 클릭해 로그가 실제로 살아 있는지 확인한다(막대의 클릭 동작이 실행될 수 있음).

종료 코드: 0 통과 · 1 실패 · 2 인자/PCDECK_HOME 거부/시험 불가 계획 · 3 판정 불가 · 4 격리 위반 · 5 중단.
결과 JSON 에는 창 제목을 남기지 않는다(창 클래스 이름과 좌표만).

좌표계: 시작 시 `SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2)` 로 물리 픽셀을 쓴다(`GetWindowRect` 는 DPI 가상화되므로 — 공식 문서). tk 시험 창을 만든 뒤 실제 사각형을 다시 읽어 요청과 다르면 중단한다.
`SendInput` 절대 좌표(0..65535)의 반올림 규칙은 문서에 없으므로 **보낸 뒤 `GetCursorPos` 로 되읽어 목표 픽셀과 일치할 때까지 보정**한다(`clickplan.converge_xy`, 이분 탐색 포함).

## isolation_check.py — 격리 검사 (RG5)

`~/.claude`·운영 데이터 폴더의 **메타데이터(목록·크기·수정 시각)만** 본다. 파일 내용은 열지 않는다(selftest 가 `open` 을 막은 채 스냅샷이 성공함을 증명).

- `~/.claude`: 설정 성격 항목(`settings.json`, `settings.local.json`, `CLAUDE.md`, `keybindings.json`, `hooks/`, `agents`, `commands`, `skills`)은 **엄격** — 하나라도 바뀌면 위반. 나머지 최상위 항목(대화 기록·캐시 등)은 다른 Claude Code 세션이 동시에 쓰므로 **참고용 건수**로만 보고한다. 심볼릭 링크(`agents` 등을 다른 폴더로 연결해 둔 경우)는 따라가지 않는다.
- 운영 데이터 폴더(`%LOCALAPPDATA%\pcdeck`, `%APPDATA%\pcdeck`): 전부 엄격. 시험 중 새로 생겨도 위반.
- 수동 사용: `python -I tests/harness/isolation_check.py snapshot --out before.json` → … → `compare --before before.json`(0 = 유지, 1 = 위반). 스냅샷에는 파일 이름이 들어가므로 `raw/` 아래에.

## 자기 시험

```powershell
python -I tests/harness/selftest.py            # 약 3분, 0 = 전부 통과. 실제 마우스는 쓰지 않는다
python -I tests/harness/selftest.py --windows  # + 화면 아래쪽에 시험 창·투명 창·가림 창을 약 1초씩 띄움(입력 없음)
```

2026-11-09 R2-T0 실행 결과(Python 3.14, 이 PC): `--windows` 포함 **113/113 통과** (R2-T0 회귀 시험 포함. 옮기기 전 R0 하네스를 같은 PC 에서 돌리면 64/65 였다: "자식 A 종료 후 감소량" 상한 50 MiB 가 경계값(40 MiB 할당 + 인터프리터 자체 약 10 MiB = 50.0)이라 흔들렸고, 여기서는 상한을 60 으로 넓혔다.)

(R0 기록) 2026-11-06 실행 결과: `--windows` 포함 65/65 통과(Private WS 합계 증가분 179.9 MiB vs 할당 180 MiB, 성능 카운터 교차 확인 219.8 vs 220.0 MiB).

가짜 대상(`fake_target.py`, root → 자식 A·B → 손자 C 의 python 프로세스 트리, 각자 지정한 MiB 를 실제로 채움)으로 합산 정확도(±5%), 프로세스 소멸·고아, 시나리오 전체를 시험하고,
클릭은 `--dry-run` 과 좌표 계산 단위 시험·판정기 결함 주입 시험만 돌린다. **실제 클릭 시험은 R0-T6 에서 사용자가 PC 를 쓰지 않는 시간에.**
가짜 대상은 강제 종료하지 않는다 — stop 파일 신호로 스스로 끝낸다.

## 공식 문서 대조 (`evidence=11`, 개발 규칙 §5 / RG6)

문서 원문은 `MicrosoftDocs/sdk-api` 저장소(learn.microsoft.com 페이지의 원본 마크다운)를 2026-11-06 에 내려받아 읽었다.

| # | 항목 | 확인한 사실 | 출처 |
|---|---|---|---|
| 1 | `QueryWorkingSet` | 핸들에 `PROCESS_QUERY_INFORMATION` + `PROCESS_VM_READ` 필요. 버퍼가 작으면 `ERROR_BAD_LENGTH` 로 실패하고 `NumberOfEntries` 에 필요한 개수가 채워짐 → 키워서 재시도. `K32QueryWorkingSet` 으로 kernel32 에서 내보냄 | https://learn.microsoft.com/en-us/windows/win32/api/psapi/nf-psapi-queryworkingset |
| 2 | `PSAPI_WORKING_SET_BLOCK` | `Shared` = "1 이면 공유 가능한 페이지, 아니면 공유 불가". `Protection`(값 0~31 → 5비트), `ShareCount`(최대 7 → 3비트), `Shared`(1비트), `Reserved`, `VirtualPage`(64비트 52비트). → **Shared 는 하위 9번째 비트**(`>> 8`) | https://learn.microsoft.com/en-us/windows/win32/api/psapi/ns-psapi-psapi_working_set_block |
| 3 | `PSAPI_WORKING_SET_INFORMATION` | 첫 필드 `NumberOfEntries`, 뒤에 블록 배열 | https://learn.microsoft.com/en-us/windows/win32/api/psapi/ns-psapi-psapi_working_set_information |
| 4 | `PROCESS_MEMORY_COUNTERS_EX` | `PrivateUsage` = `PagefileUsage` = 프로세스의 **커밋 차지**(private 메모리 중 커밋된 총량) = 작업 관리자의 Private Bytes 계열 | https://learn.microsoft.com/en-us/windows/win32/api/psapi/ns-psapi-process_memory_counters_ex |
| 5 | `GetProcessMemoryInfo` | `PROCESS_QUERY_INFORMATION` **또는** `PROCESS_QUERY_LIMITED_INFORMATION` 이면 충분(Vista 이후) → Private WS 를 못 열어도 Private Bytes 는 읽는 폴백 근거 | https://learn.microsoft.com/en-us/windows/win32/api/psapi/nf-psapi-getprocessmemoryinfo |
| 6 | `CreateToolhelp32Snapshot` / `PROCESSENTRY32W` | `TH32CS_SNAPPROCESS` 로 프로세스 목록, `th32ParentProcessID` 로 부모 PID | https://learn.microsoft.com/en-us/windows/win32/api/tlhelp32/nf-tlhelp32-createtoolhelp32snapshot , …/ns-tlhelp32-processentry32w |
| 7 | `GetProcessTimes` | `PROCESS_QUERY_INFORMATION` 또는 `PROCESS_QUERY_LIMITED_INFORMATION` 필요 → 생성 시각으로 PID 재사용 방어 | https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-getprocesstimes |
| 8 | `SendInput` / `MOUSEINPUT` | `cbSize` 가 `INPUT` 크기가 아니면 실패(→ 64비트 40바이트를 selftest 로 확인). **UIPI 의 적용을 받음**(같거나 낮은 무결성 수준의 창에만 입력 가능, 차단돼도 오류 코드가 안 나옴). 절대 좌표는 0~65535, `MOUSEEVENTF_VIRTUALDESK` 면 가상 데스크톱 전체에 매핑. **반올림 규칙은 문서에 없음** → 되읽기 보정 | https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-sendinput , …/ns-winuser-mouseinput |
| 9 | `GetWindowRect` | **right/bottom 은 배타적**("(right, bottom) 의 픽셀은 사각형 바로 바깥"). **DPI 가상화됨** → DPI 인식 선언 필요 | https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getwindowrect |
| 10 | `SetProcessDpiAwarenessContext` | `DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2` = `(DPI_AWARENESS_CONTEXT)-4`. 이미 설정돼 있으면 `ERROR_ACCESS_DENIED` | https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setprocessdpiawarenesscontext |
| 11 | `GetSystemMetrics` / `WindowFromPoint` | `SM_X/YVIRTUALSCREEN`(76/77), `SM_CX/CYVIRTUALSCREEN`(78/79) = 모든 모니터의 경계 사각형. `WindowFromPoint` 는 입력을 보내지 않는 조회이며 숨김·비활성 창은 반환하지 않음 | https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getsystemmetrics , …/nf-winuser-windowfrompoint |

**대조하지 못한 것**: 성능 카운터 `Win32_PerfFormattedData_PerfProc_Process.WorkingSetPrivate` 의 공식 문서 원문은 이번에 내려받지 못했다(저장소 경로 404). 그래서 이 카운터는 **정의의 근거가 아니라 selftest 의 교차 확인용 보조 증거**로만 쓴다(Private WS 의 정의 근거는 위 1·2번).
Private WS 계산이 `Shared` 비트("공유 가능")를 기준으로 하므로 현재 다른 프로세스와 실제로 공유 중이 아니어도 이미지·매핑 섹션 페이지는 제외된다 — 04 §3.1 의 작업 관리자 계열 수치와 같은 의미다.

## 한계

- 64비트 파이썬·Windows 전용. 대형 페이지(large page)·AWE 페이지는 `QueryWorkingSet` 에 안 잡힌다(문서의 `QueryWorkingSetEx` 안내) — 일반 앱 스켈레톤에는 해당 없음.
- `--name` 으로 잡는 트리는 **부모 PID 관계**를 따른다. 여러 앱이 공유하는 WebView2 브라우저 프로세스가 다른 앱의 자식으로 떠 있으면 합산에서 빠지거나 다른 앱 것이 섞일 수 있다 — S-1 에서는 스켈레톤 하나만 띄운 상태로 잴 것.
- 권한이 낮은 프로세스에서 관리자 권한 프로세스는 열 수 없다(`incomplete`). pcdeck 은 관리자 권한을 쓰지 않으므로 해당 없음.
- `SendInput` 은 UIPI 때문에 관리자 권한 창에는 클릭이 안 들어갈 수 있다. 대상·시험 모두 일반 권한으로 띄울 것.
- 시험 창은 일반 z 순서(항상-위 아님)지만 만든 직후 일반 창들의 맨 위로 올린다. 그래도 항상-위 창(다른 앱의 항상-위 창 등)이 가리면 사전 점검이
  잡아 `INCONCLUSIVE` 로 끝낸다(R2-T0) — 이때는 그 창을 치우고 다시 한다.
- **미검증(R0-T6 로 이월)**: 실제 마우스 경로(SendInput 이동·클릭, tk 수신, 투명 창 흡수)는 이번 회차에서 실행하지 않았다. 구조체 크기·정규화 수렴·판정기·dry-run 만 검증했다.
- 측정 시각은 `time.monotonic()` 기준 상대 초이고 표본 간격은 sleep 스케줄이라 프로세스가 많으면 표본 1회에 수십 ms 가 더 걸린다.
