//! 03 §4.3 DDL 원문 — 지금까지 배포한 스키마 버전이 쓰는 테이블만(R1 = v1, R2 = v2, R2b = v3, R3 = v4, R4 = v5, R5 = v6, R9 = v7).
//! **이미 있는 상수는 고치지 않는다.** 새 버전은 새 상수(`R2_TABLES` …)를 더한다. 03 이 이미 배포한 테이블의 정의를 바꾸면
//! (R5 의 `devices`) 새 상수에 새 정의를 두고 마이그레이션이 그 테이블을 다시 만든다 — 옛 상수는 옛 버전 DB 를 만드는 단계의
//! 원문으로 남고, `tests/doc_contract.rs` 는 테이블마다 **가장 새 정의**를 03 과 대조한다.
//!
//! 이 파일의 각 문자열은 `docs/plan/03-features.md` §4.3 의 해당 `CREATE` 문(주석 포함)과
//! 글자 단위로 같아야 한다. `tests/doc_contract.rs` 가 원문과 대조한다. 03 이 바뀌면 03 을
//! 먼저 고치고(원장) 이 파일을 다시 옮긴다.
//!
//! `devices`·`mode_presets`·`mode_runs` 는 R1 기능이 쓰지 않지만 넣었다: R1 테이블의 외래 키
//! (`event_log.actor_device_id`·`run_id`, `resource_samples.active_run_id`, `alerts.preset_id`·
//! `acted_run_id`)가 이 테이블을 가리키고, SQLite 는 `foreign_keys=ON` 에서 부모 테이블이 없으면
//! NULL 값을 넣을 때도 "no such table" 로 실패한다(2026-11-06 실측).

/// (테이블 이름, 그 테이블의 CREATE TABLE 문과 뒤따르는 CREATE INDEX 문들)
pub const R1_TABLES: &[(&str, &[&str])] = &[
    (
        "schema_meta",
        &[
            r##"CREATE TABLE schema_meta (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  schema_version INTEGER NOT NULL,
  app_version TEXT NOT NULL,
  migrated_at_ms INTEGER NOT NULL
);"##,
        ],
    ),
    (
        "settings",
        &[
            r##"CREATE TABLE settings (
  setting_key TEXT PRIMARY KEY,                 -- 예: telemetry_enabled, bar_shape, quarantine_root, update_check_enabled, self_memory_limit_mib, sample_interval_sec, capture_exclude, presentation_mode, bar_show_disk, remote_apply_confirm (전체 목록과 소비 모듈은 §4.6)
  value TEXT NOT NULL,
  updated_at_ms INTEGER NOT NULL,
  consumer TEXT NOT NULL,                       -- 이 값을 실제로 쓰는 모듈 이름 (IF-08)
  applied_at_ms INTEGER,                        -- 소비 모듈이 ack 한 시각. NULL = 저장됨, 적용 확인 전
  applied_by TEXT
);"##, // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
        ],
    ),
    (
        "devices",
        &[
            r##"CREATE TABLE devices (
  device_id TEXT PRIMARY KEY,                   -- 공개 키 SHA-256 의 앞 16바이트(hex). 하드웨어 정보가 아니다
  display_name TEXT NOT NULL,
  is_self INTEGER NOT NULL DEFAULT 0 CHECK (is_self IN (0, 1)),
  is_hq INTEGER NOT NULL DEFAULT 0 CHECK (is_hq IN (0, 1)),
  public_key BLOB NOT NULL,                     -- Ed25519 공개 키 32바이트 (공개 정보)
  key_ref TEXT,                                 -- is_self=1 일 때만: OS 보안 저장소 항목 이름 (값이 아님)
  trust_state TEXT NOT NULL CHECK (trust_state IN ('self', 'trusted', 'revoked')),
  perm_peer_to_me TEXT NOT NULL DEFAULT 'none' CHECK (perm_peer_to_me IN ('none', 'view', 'control')),
  perm_me_to_peer TEXT NOT NULL DEFAULT 'none' CHECK (perm_me_to_peer IN ('none', 'view', 'control')),
  allow_remote_cleanup INTEGER NOT NULL DEFAULT 0 CHECK (allow_remote_cleanup IN (0, 1)),  -- [v1.1-②] 이 PC(받는 쪽)가 그 기기의 원격 정리 실행을 허용하는가. 받는 쪽 사용자만 바꾼다 (F-19.1)
  allow_remote_power INTEGER NOT NULL DEFAULT 0 CHECK (allow_remote_power IN (0, 1)),      -- [v1.1-②] 이 PC 가 그 기기의 원격 재시작·절전을 허용하는가 (F-19.1)
  transport TEXT NOT NULL DEFAULT 'lan' CHECK (transport IN ('lan', 'manual_address', 'relay')),
  last_address TEXT,
  manual_address TEXT,                          -- 사용자가 직접 입력한 주소(예: Tailscale 이름). 프로그램에 기본값 없음
  mac_addresses_json TEXT,                      -- 깨우기 대행용. 상대가 연결된 동안 알려 준 값
  os_build TEXT,
  app_version TEXT,
  paired_at_ms INTEGER,
  revoked_at_ms INTEGER,
  last_seen_at_ms INTEGER,
  last_commit_ratio REAL,                       -- 마지막으로 받은 상태 요약
  last_disk_free_bytes INTEGER,
  last_active_mode TEXT,
  last_msg_counter_in INTEGER NOT NULL DEFAULT 0  -- 재전송 방지: 이 값 이하의 카운터는 거부
);"##, // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
            r##"CREATE UNIQUE INDEX idx_devices_public_key ON devices(public_key);"##,
            r##"CREATE UNIQUE INDEX idx_devices_single_hq ON devices(is_hq) WHERE is_hq = 1;"##,
        ],
    ),
    (
        "mode_presets",
        &[
            r##"CREATE TABLE mode_presets (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  name TEXT NOT NULL UNIQUE,
  kind TEXT NOT NULL DEFAULT 'custom' CHECK (kind IN ('class', 'record', 'dev', 'custom', 'optimize')),  -- 'optimize' = 일괄 최적화 내장 모드 1개 [v1.1-③] (F-18.5 — 항목은 ② 의 무거운 앱)
  enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
  triggers_json TEXT NOT NULL DEFAULT '[]',     -- 항목 {type: pressure|process_started|schedule, param}. 수동 실행은 항상 가능. schedule 은 P1(F-15) 전까지 쓰지 않는다
  auto_apply INTEGER NOT NULL DEFAULT 0 CHECK (auto_apply IN (0, 1)),
  countdown_sec INTEGER NOT NULL DEFAULT 10,
  power_plan_guid TEXT,
  keep_awake INTEGER NOT NULL DEFAULT 0 CHECK (keep_awake IN (0, 1)),
  pause_cloud INTEGER NOT NULL DEFAULT 0 CHECK (pause_cloud IN (0, 1)),
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL
);"##, // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
            r##"CREATE UNIQUE INDEX idx_mode_presets_single_optimize ON mode_presets(kind) WHERE kind = 'optimize';"##,
        ],
    ),
    (
        "mode_runs",
        &[
            r##"CREATE TABLE mode_runs (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  preset_id INTEGER REFERENCES mode_presets(id),
  preset_name TEXT NOT NULL,                    -- 실행 당시 이름(모드가 나중에 지워져도 기록이 읽힌다)
  trigger_source TEXT NOT NULL CHECK (trigger_source IN ('manual', 'alert_click', 'auto', 'schedule', 'remote')),
  requested_by_device_id TEXT REFERENCES devices(device_id),
  auto_applied INTEGER NOT NULL DEFAULT 0 CHECK (auto_applied IN (0, 1)),
  state TEXT NOT NULL CHECK (state IN ('applying', 'active', 'reverting', 'reverted', 'revert_failed', 'completed')),  -- 'completed' = 되돌릴 동작이 없는 실행의 끝(일괄 최적화 ①) [v1.1-③]
  started_at_ms INTEGER NOT NULL,
  applied_at_ms INTEGER,
  reverted_at_ms INTEGER,
  recovered_at_ms INTEGER,                      -- 중단 복구로 처리된 시각. NULL = 정상 종료
  commit_before_bytes INTEGER,
  commit_after_bytes INTEGER,
  avail_phys_before_bytes INTEGER,
  avail_phys_after_bytes INTEGER,
  avail_phys_recheck_bytes INTEGER,             -- [v1.1 K-55] 일괄 최적화 ① 의 5분 뒤 가용 메모리 (F-18.7). 다른 실행은 NULL
  refused_count INTEGER NOT NULL DEFAULT 0,
  failed_count INTEGER NOT NULL DEFAULT 0,
  note TEXT
);"##, // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
        ],
    ),
    (
        "resource_samples",
        &[
            r##"CREATE TABLE resource_samples (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  ts_ms INTEGER NOT NULL,
  commit_used_bytes INTEGER NOT NULL,           -- 약속된 메모리 총량 (CommitTotal)
  commit_limit_bytes INTEGER NOT NULL,          -- 약속 가능한 상한 (CommitLimit)
  avail_phys_bytes INTEGER NOT NULL,
  total_phys_bytes INTEGER NOT NULL,
  pagefile_used_bytes INTEGER,                  -- 증상 지표. 게이지로 쓰지 않는다
  cpu_percent REAL,                             -- 0~100. 기준 = 시스템 전체 사용률을 전체 논리 프로세서 수로 나눈 값 (app_self_samples.cpu_percent 와 같은 기준)
  disk_free_bytes INTEGER,                      -- 시스템 드라이브
  disk_total_bytes INTEGER,
  on_battery INTEGER CHECK (on_battery IN (0, 1)),
  active_run_id INTEGER REFERENCES mode_runs(id), -- 샘플 시점에 활성이던 모드 실행 (E2 비교용)
  -- 아래 5개는 E1(끊김 원인 판정) 계측이다 [재작업1-d]. 값을 얻지 못하면 NULL (0 으로 채우지 않는다). Windows 에서 얻는 경로는 IF-10 의 E1 계측 행, 전부 미대조(U-35)
  page_input_per_sec REAL,                      -- 초당 하드 페이지 입력 수 (작업 집합이 비워져 디스크에서 다시 읽는 정도)
  disk_queue_length REAL,                       -- 시스템 드라이브의 디스크 큐 길이
  gpu_util_percent REAL,                        -- 0~100. GPU 엔진 사용률 (여러 GPU 합산 방식은 S-10 에서 확정)
  net_recv_bytes_per_sec INTEGER,               -- 모든 물리 어댑터 합. 가상 어댑터 이중 합산 금지
  net_sent_bytes_per_sec INTEGER
);"##, // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
            r##"CREATE INDEX idx_resource_samples_ts ON resource_samples(ts_ms);"##,
        ],
    ),
    (
        "process_snapshots",
        &[
            r##"CREATE TABLE process_snapshots (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  ts_ms INTEGER NOT NULL,
  sample_id INTEGER REFERENCES resource_samples(id),
  exe_name TEXT NOT NULL,                       -- 실행 파일 이름으로 묶음. 읽을 수 없는 프로세스는 '(unreadable)'
  process_count INTEGER NOT NULL,
  commit_bytes INTEGER,
  working_set_bytes INTEGER,
  cpu_percent_avg REAL
);"##, // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
            r##"CREATE INDEX idx_process_snapshots_ts ON process_snapshots(ts_ms);"##,
        ],
    ),
    (
        "alerts",
        &[
            r##"CREATE TABLE alerts (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  rule_key TEXT NOT NULL,                       -- 예: pressure_commit, disk_low, proc_started:zoom.exe, ledger_mismatch, quarantine_volume_detached
  severity TEXT NOT NULL CHECK (severity IN ('info', 'warn', 'critical')),
  message TEXT NOT NULL,
  state TEXT NOT NULL DEFAULT 'open' CHECK (state IN ('open', 'acted', 'snoozed', 'dismissed', 'expired')),
  created_at_ms INTEGER NOT NULL,
  expires_at_ms INTEGER,
  snoozed_until_ms INTEGER,                     -- 최대 8시간
  muted_until_ms INTEGER,                       -- 같은 rule_key 음소거. 최대 30일, 설정 화면에서 해제
  suppressed_count INTEGER NOT NULL DEFAULT 0,  -- 쿨다운·음소거로 생략한 횟수
  preset_id INTEGER REFERENCES mode_presets(id),
  acted_run_id INTEGER REFERENCES mode_runs(id)
);"##, // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
            r##"CREATE INDEX idx_alerts_rule ON alerts(rule_key, created_at_ms);"##,
        ],
    ),
    (
        "app_self_samples",
        &[
            r##"CREATE TABLE app_self_samples (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  ts_ms INTEGER NOT NULL,
  core_private_bytes INTEGER NOT NULL,
  child_private_bytes INTEGER NOT NULL,         -- 웹뷰 등 자식 프로세스 합계
  total_private_bytes INTEGER NOT NULL,         -- 위 둘의 합
  private_working_set_bytes INTEGER,            -- 중복 집계를 피한 물리 메모리 사용량
  cpu_percent REAL,                             -- 0~100. 기준 = pcdeck 프로세스 트리(코어 + 웹뷰 등 자식) 합산 사용률을 전체 논리 프로세서 수로 나눈 값 (resource_samples.cpu_percent 와 같은 기준) [재작업1-c]
  handle_count INTEGER,
  uptime_ms INTEGER NOT NULL,
  dashboard_open INTEGER NOT NULL CHECK (dashboard_open IN (0, 1)),
  app_version TEXT NOT NULL
);"##, // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
            r##"CREATE INDEX idx_app_self_samples_ts ON app_self_samples(ts_ms);"##,
        ],
    ),
    (
        "event_log",
        &[
            r##"CREATE TABLE event_log (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  ts_ms INTEGER NOT NULL,
  level TEXT NOT NULL CHECK (level IN ('info', 'warn', 'error')),
  kind TEXT NOT NULL,                           -- 어휘는 §4.5 의 표가 전부다. 표에 없는 값을 코드에서 쓰면 시험이 실패한다(AC-48) [재작업1-b]
  actor TEXT NOT NULL CHECK (actor IN ('user', 'auto', 'system', 'remote')),
  actor_device_id TEXT REFERENCES devices(device_id),
  subject TEXT,
  detail_json TEXT,                             -- 마스킹된 상세. 시크릿·프롬프트·명령줄 금지
  run_id INTEGER REFERENCES mode_runs(id)
);"##, // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
            r##"CREATE INDEX idx_event_log_kind ON event_log(kind, ts_ms);"##,
        ],
    ),
];

/// R2(스키마 버전 2)가 더하는 테이블 — 작업 모드 엔진(IF-06)의 계획 항목과 실행 동작 기록.
/// `mode_presets`·`mode_runs` 는 R1 이 외래 키 부모로 이미 만들었으므로 여기 없다.
/// 규칙은 위 [`R1_TABLES`] 와 같다(03 §4.3 원문 글자 그대로, `tests/doc_contract.rs` 가 대조).
pub const R2_TABLES: &[(&str, &[&str])] = &[
    (
        "mode_preset_items",
        &[
            r##"CREATE TABLE mode_preset_items (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  preset_id INTEGER NOT NULL REFERENCES mode_presets(id),
  seq INTEGER NOT NULL,
  item_type TEXT NOT NULL CHECK (item_type IN ('close_app', 'throttle_app')),
  exe_name TEXT NOT NULL,
  display_name TEXT,
  exe_path TEXT,                                -- 되돌릴 때 다시 실행할 경로. 명령줄 인자는 저장하지 않는다
  custom_args TEXT,                             -- 사용자가 직접 입력한 인자만
  restore_policy TEXT NOT NULL DEFAULT 'relaunch' CHECK (restore_policy IN ('relaunch', 'none', 'ask')),
  close_timeout_ms INTEGER NOT NULL DEFAULT 8000,
  enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1))
);"##, // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
        ],
    ),
    (
        "mode_run_actions",
        &[
            r##"CREATE TABLE mode_run_actions (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  run_id INTEGER NOT NULL REFERENCES mode_runs(id),
  seq INTEGER NOT NULL,                         -- 실행 순서. 되돌릴 때는 역순
  action_type TEXT NOT NULL CHECK (action_type IN ('close_app', 'throttle_app', 'set_power_plan', 'keep_awake', 'pause_cloud', 'trim_working_set')),  -- 'trim_working_set' = 일괄 최적화 ① (되돌릴 것 없음) [v1.1-③]
  target TEXT NOT NULL,                         -- 실행 파일 이름 / 전원 계획 식별자 / 클라우드 루트 id
  before_state_json TEXT NOT NULL,              -- 되돌리기의 근거. 실행 전에 기록한다. 명령줄·시크릿 제외. trim_working_set 은 작업 집합 바이트
  after_state_json TEXT,
  status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'done', 'refused', 'failed', 'skipped', 'reverted', 'revert_failed')),
  reason TEXT,                                  -- 예: timeout, dialog_suspected, access_denied, elevated_process, interrupted
  commit_freed_bytes INTEGER,
  executed_at_ms INTEGER,
  reverted_at_ms INTEGER
);"##, // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
            r##"CREATE INDEX idx_mode_run_actions_run ON mode_run_actions(run_id, seq);"##,
        ],
    ),
];

/// R2b(스키마 버전 3)가 더하는 테이블 — 위젯 타이머(F-10.1)·메모(F-10.2). 03 §4.3 에 이 두 테이블의 색인은 없다
/// (행 수가 사람이 누른 횟수만큼이라 작다 — core `widgets` 머리말). 규칙은 위 [`R1_TABLES`] 와 같다(03 원문 글자 그대로,
/// `tests/doc_contract.rs` 가 대조).
pub const R2B_TABLES: &[(&str, &[&str])] = &[
    (
        "widget_notes",
        &[
            r##"CREATE TABLE widget_notes (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  body TEXT NOT NULL,                           -- 암호화하지 않음. 입력창에 안내 문구
  pinned INTEGER NOT NULL DEFAULT 0 CHECK (pinned IN (0, 1)),
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL
);"##, // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
        ],
    ),
    (
        "widget_timers",
        &[
            r##"CREATE TABLE widget_timers (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  label TEXT,
  duration_ms INTEGER NOT NULL,
  started_at_ms INTEGER NOT NULL,
  ends_at_ms INTEGER NOT NULL,
  remaining_ms INTEGER,                         -- 일시정지 중일 때 남은 시간
  state TEXT NOT NULL CHECK (state IN ('running', 'paused', 'done', 'cancelled'))
);"##, // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
        ],
    ),
];

/// R3(스키마 버전 4)가 더하는 테이블 — 저장공간 정리·격리 원장·클라우드 온라인 전용 (MASTERPLAN-R3 D-14).
/// 만드는 순서는 03 §4.3 의 순서 그대로다. `cleanup_items.ledger_id` → `quarantine_ledger` 는 아직 없는 테이블을 가리키지만
/// SQLite 는 외래 키를 CREATE 때가 아니라 DML 때 검사하므로 문제없다(`tests/storage_t0_schema.rs` 가 확인).
/// 규칙은 위 [`R1_TABLES`] 와 같다(03 원문 글자 그대로, `tests/doc_contract.rs` 가 대조).
pub const R3_TABLES: &[(&str, &[&str])] = &[
    (
        "cleanup_rules",
        &[
            r##"CREATE TABLE cleanup_rules (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  rule_key TEXT NOT NULL UNIQUE,
  category TEXT NOT NULL CHECK (category IN ('regenerable', 'cloud_local_copy', 'work_folder', 'reacquirable', 'large_file', 'system_info', 'unknown')),
  label_ko TEXT NOT NULL,
  explanation_ko TEXT NOT NULL,                 -- 비전문가가 읽는 설명
  path_pattern TEXT NOT NULL,
  kind TEXT NOT NULL CHECK (kind IN ('regenerable_delete', 'quarantine_move', 'info_only')),
  min_age_days INTEGER NOT NULL DEFAULT 0,
  builtin INTEGER NOT NULL CHECK (builtin IN (0, 1)),
  enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
  CHECK (builtin = 1 OR kind <> 'regenerable_delete')   -- 직접 삭제 권한은 내장 규칙 한정 (F-03.17)
);"##, // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
        ],
    ),
    (
        "cleanup_scans",
        &[
            r##"CREATE TABLE cleanup_scans (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  started_at_ms INTEGER NOT NULL,
  finished_at_ms INTEGER,
  scope TEXT NOT NULL CHECK (scope IN ('rules', 'folder', 'profile_large')),
  root_path TEXT,
  status TEXT NOT NULL DEFAULT 'running' CHECK (status IN ('running', 'done', 'cancelled', 'failed')),
  bytes_seen INTEGER NOT NULL DEFAULT 0,
  item_count INTEGER NOT NULL DEFAULT 0,
  requested_by_device_id TEXT REFERENCES devices(device_id)  -- [v1.1-②] 원격 정리 미리보기·실행을 요청한 기기. NULL = 이 PC 사용자 (F-19.3~19.4)
);"##, // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
        ],
    ),
    (
        "cleanup_items",
        &[
            r##"CREATE TABLE cleanup_items (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  scan_id INTEGER NOT NULL REFERENCES cleanup_scans(id),
  rule_id INTEGER REFERENCES cleanup_rules(id),
  path TEXT NOT NULL,
  category TEXT NOT NULL CHECK (category IN ('regenerable', 'cloud_local_copy', 'work_folder', 'reacquirable', 'large_file', 'system_info', 'unknown')),
  size_bytes INTEGER NOT NULL,
  last_modified_at_ms INTEGER,
  proposed_action TEXT NOT NULL CHECK (proposed_action IN ('delete_regenerable', 'quarantine', 'online_only', 'info_only')),
  recommended INTEGER NOT NULL DEFAULT 0 CHECK (recommended IN (0, 1)),
  selected INTEGER NOT NULL DEFAULT 0 CHECK (selected IN (0, 1)),
  explanation_ko TEXT,
  executed_action TEXT CHECK (executed_action IN ('deleted', 'quarantined', 'online_only')),
  executed_at_ms INTEGER,
  result TEXT CHECK (result IN ('ok', 'failed', 'skipped', 'changed_since_preview', 'refused_path', 'locked')),
  ledger_id INTEGER REFERENCES quarantine_ledger(id),
  error_detail TEXT
);"##,
            r##"CREATE INDEX idx_cleanup_items_scan ON cleanup_items(scan_id);"##,
        ],
    ),
    (
        "quarantine_ledger",
        &[
            r##"CREATE TABLE quarantine_ledger (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  item_id INTEGER REFERENCES cleanup_items(id),
  original_path TEXT NOT NULL,
  quarantine_path TEXT NOT NULL,
  is_directory INTEGER NOT NULL CHECK (is_directory IN (0, 1)),
  size_bytes INTEGER NOT NULL,
  content_hash TEXT,
  hash_kind TEXT CHECK (hash_kind IN ('file_sha256', 'dir_manifest_sha256')),
  same_volume INTEGER NOT NULL CHECK (same_volume IN (0, 1)),   -- 1 이면 이동만으로는 공간이 늘지 않는다
  quarantine_volume_id TEXT,                    -- 격리 위치 볼륨의 고유 식별자(드라이브 문자는 분리·재연결 때 바뀔 수 있어 쓰지 않는다). F-03.20: 이 볼륨이 연결되어 있지 않으면 '원장 불일치'가 아니라 '보관함 드라이브 분리됨' [재작업1-j]
  state TEXT NOT NULL CHECK (state IN ('moving', 'verified', 'source_removed', 'restored', 'purged', 'failed')),
  moved_at_ms INTEGER NOT NULL,
  retention_until_ms INTEGER,                   -- 이 시각 뒤에는 '영구 삭제 후보' 배지만 붙는다. 자동 삭제 없음
  restored_at_ms INTEGER,
  restore_path TEXT,                            -- 원위치가 점유돼 있어 새 이름으로 복원한 경우의 실제 경로
  purged_at_ms INTEGER,
  note TEXT
);"##, // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
        ],
    ),
    (
        "cloud_roots",
        &[
            r##"CREATE TABLE cloud_roots (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  provider_key TEXT NOT NULL,                   -- onedrive, dropbox, gdrive, icloud, box, nextcloud, other
  display_name TEXT NOT NULL,
  root_path TEXT NOT NULL UNIQUE,
  sync_root_id TEXT NOT NULL,                   -- SyncRootManager 항목 이름
  client_exe_name TEXT,                         -- 동기화 앱 프로세스 이름(모드의 pause_cloud 용)
  trust_level TEXT NOT NULL DEFAULT 'experimental' CHECK (trust_level IN ('verified', 'experimental', 'unsupported')),
  visible INTEGER NOT NULL DEFAULT 1 CHECK (visible IN (0, 1)),   -- 0 이면 화면에서 숨김 (감지 안 됨)
  detected_at_ms INTEGER NOT NULL,
  last_seen_at_ms INTEGER NOT NULL
);"##, // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
        ],
    ),
    (
        "cloud_actions",
        &[
            r##"CREATE TABLE cloud_actions (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  cloud_root_id INTEGER NOT NULL REFERENCES cloud_roots(id),
  run_id INTEGER REFERENCES mode_runs(id),
  action_type TEXT NOT NULL CHECK (action_type IN ('set_online_only', 'stop_client', 'restart_client')),
  target_path TEXT,
  files_matched INTEGER,
  bytes_before INTEGER,                         -- 실행 전 로컬 사용량
  bytes_estimated_freed INTEGER,
  verified_freed_bytes INTEGER,                 -- 실행 N분 뒤 다시 잰 실제 감소량
  requested_at_ms INTEGER NOT NULL,
  verify_due_at_ms INTEGER,
  verified_at_ms INTEGER,
  result TEXT NOT NULL DEFAULT 'requested' CHECK (result IN ('requested', 'verified', 'no_effect', 'partial', 'failed')),
  note TEXT
);"##, // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
        ],
    ),
];

/// R4(스키마 버전 5)가 더하는 테이블 — Claude Code 상태 칩(F-04, IF-02, MASTERPLAN-R4 D-9). 03 §4.3 원문 글자 그대로
/// (`tests/doc_contract.rs`·`tests/claude_schema.rs` 가 대조). 순서 = 03 순서(부모 `claude_sessions` 먼저).
pub const R4_TABLES: &[(&str, &[&str])] = &[
    (
        "claude_sessions",
        &[
            r##"CREATE TABLE claude_sessions (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  session_id TEXT NOT NULL UNIQUE,
  pid INTEGER,
  cwd_label TEXT,                               -- 작업 폴더의 마지막 이름만 (전체 경로 저장 안 함)
  session_name TEXT,
  status TEXT NOT NULL CHECK (status IN ('working', 'waiting_input', 'done', 'idle', 'ended', 'unknown')),
  status_source TEXT CHECK (status_source IN ('hook', 'session_file')),
  status_updated_at_ms INTEGER,
  first_seen_at_ms INTEGER NOT NULL,
  last_seen_at_ms INTEGER NOT NULL,
  ended_at_ms INTEGER
);"##, // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
        ],
    ),
    (
        "claude_events",
        &[
            r##"CREATE TABLE claude_events (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  session_pk INTEGER NOT NULL REFERENCES claude_sessions(id),
  source TEXT NOT NULL CHECK (source IN ('hook', 'session_file')),
  event_name TEXT NOT NULL,                     -- hook: 이벤트 이름 / session_file: status_change
  notification_type TEXT,
  raw_status TEXT,                              -- 세션 파일의 status 원문 (E4 일치율 계산용)
  status_after TEXT,
  received_at_ms INTEGER NOT NULL
);"##, // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
            r##"CREATE INDEX idx_claude_events_session ON claude_events(session_pk, received_at_ms);"##,
        ],
    ),
];

/// R5(스키마 버전 6)가 더하거나 다시 만드는 테이블 — 내 기기 페어링(MASTERPLAN-R5 D-1.2, PAIRING-SPEC v0.2.3).
/// 03 §4.3 원문 글자 그대로(`tests/doc_contract.rs` 가 대조).
///
/// - `devices`: v1 에 이미 있다. 03 정정 P-9(열 `last_msg_counter_out`)·P-16(`public_key` 주석 X25519)·P-21(`perm_*` CHECK 에
///   `'relay'`)·P-27(`trust_state` CHECK 에 `'pending'`)로 정의가 바뀌었다. v6 마이그레이션은 열을 더하고 저장된 정의를 이
///   원문으로 바꾼다(`migrate::v6_r5_tables` — 행·색인 그대로, 아래 두 색인 문은 v6 에서 다시 실행하지 않는다). 옛 정의는
///   [`R1_TABLES`] 에 그대로 남는다(v1~v5 DB 를 만드는 단계와 시험이 쓴다 — 고치지 않는다).
/// - `pairing_attempts`: 새 테이블(03 §4.3 원문). 보존 90일(03 §4.2 — `peers::store::prune_pairing_attempts`).
pub const R5_TABLES: &[(&str, &[&str])] = &[
    (
        "devices",
        &[
            r##"CREATE TABLE devices (
  device_id TEXT PRIMARY KEY,                   -- 공개 키 SHA-256 의 앞 16바이트(hex). 하드웨어 정보가 아니다
  display_name TEXT NOT NULL,
  is_self INTEGER NOT NULL DEFAULT 0 CHECK (is_self IN (0, 1)),
  is_hq INTEGER NOT NULL DEFAULT 0 CHECK (is_hq IN (0, 1)),
  public_key BLOB NOT NULL,                     -- X25519 정적 공개 키 32바이트, RFC 7748 표기 (공개 정보) [R5 P-16]
  key_ref TEXT,                                 -- is_self=1 일 때만: OS 보안 저장소 항목 이름 (값이 아님)
  trust_state TEXT NOT NULL CHECK (trust_state IN ('self', 'trusted', 'revoked', 'pending')),  -- [R5 P-27] 'pending' = 조이너가 ack 를 보낸 뒤 첫 연결 요청 성공 전 (PAIRING-SPEC §4.6 O-4)
  perm_peer_to_me TEXT NOT NULL DEFAULT 'none' CHECK (perm_peer_to_me IN ('none', 'view', 'relay', 'control')),  -- [R5 P-21] 권한 3단계. 비교는 순위 none < view < relay < control 로만 한다(문자열 비교 금지)
  perm_me_to_peer TEXT NOT NULL DEFAULT 'none' CHECK (perm_me_to_peer IN ('none', 'view', 'relay', 'control')),  -- [R5 P-21] 상대가 이 PC 에 준 단계(표시·경로 선택용 — 판정은 받는 쪽)
  allow_remote_cleanup INTEGER NOT NULL DEFAULT 0 CHECK (allow_remote_cleanup IN (0, 1)),  -- [v1.1-②] 이 PC(받는 쪽)가 그 기기의 원격 정리 실행을 허용하는가. 받는 쪽 사용자만 바꾼다 (F-19.1)
  allow_remote_power INTEGER NOT NULL DEFAULT 0 CHECK (allow_remote_power IN (0, 1)),      -- [v1.1-②] 이 PC 가 그 기기의 원격 재시작·절전을 허용하는가 (F-19.1)
  transport TEXT NOT NULL DEFAULT 'lan' CHECK (transport IN ('lan', 'manual_address', 'relay')),
  last_address TEXT,
  manual_address TEXT,                          -- 사용자가 직접 입력한 주소(예: Tailscale 이름). 프로그램에 기본값 없음
  mac_addresses_json TEXT,                      -- 깨우기 대행용. 상대가 연결된 동안 알려 준 값
  os_build TEXT,
  app_version TEXT,
  paired_at_ms INTEGER,
  revoked_at_ms INTEGER,
  last_seen_at_ms INTEGER,
  last_commit_ratio REAL,                       -- 마지막으로 받은 상태 요약
  last_disk_free_bytes INTEGER,
  last_active_mode TEXT,
  last_msg_counter_in INTEGER NOT NULL DEFAULT 0,  -- 재전송 방지: 이 값 이하의 카운터는 거부
  last_msg_counter_out INTEGER NOT NULL DEFAULT 0  -- [R5 P-9] 보내는 쪽 카운터: 보내기 전에 +1 해 커밋(재시작해도 줄지 않음). 페어링 성공 트랜잭션에서 in·out = 0
);"##, // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
            r##"CREATE UNIQUE INDEX idx_devices_public_key ON devices(public_key);"##,
            r##"CREATE UNIQUE INDEX idx_devices_single_hq ON devices(is_hq) WHERE is_hq = 1;"##,
        ],
    ),
    (
        "pairing_attempts",
        &[r##"CREATE TABLE pairing_attempts (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  role TEXT NOT NULL CHECK (role IN ('host', 'joiner')),
  started_at_ms INTEGER NOT NULL,
  expires_at_ms INTEGER NOT NULL,
  peer_label TEXT,                              -- 상대가 스스로 밝힌 이름 (검증되지 않은 값)
  peer_address TEXT,
  wrong_code_count INTEGER NOT NULL DEFAULT 0,
  locked_until_ms INTEGER,                      -- 코드 입력 잠금 해제 시각. [새 코드 만들기]가 이 값을 지운다
  result TEXT NOT NULL DEFAULT 'pending' CHECK (result IN ('pending', 'approved', 'rejected', 'expired', 'locked', 'cancelled', 'wrong_code')),
  finished_at_ms INTEGER,
  device_id TEXT REFERENCES devices(device_id)  -- 성공했을 때 만들어진 기기
);"##], // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
    ),
];

/// v1 의 `devices` 정의([`R1_TABLES`])에서 v6 정의([`R5_TABLES`])로 바뀐 줄 — (v1 줄, v6 줄). 03 정정 P-9·P-16·P-21·P-27 이
/// 이것뿐임을 `tests/doc_contract.rs` 가 확인한다(v1 원문에 이 치환을 하면 03 의 현재 원문과 글자 단위로 같아야 한다).
pub const DEVICES_V1_TO_V6_LINES: &[(&str, &str)] = &[
    (
        "  public_key BLOB NOT NULL,                     -- Ed25519 공개 키 32바이트 (공개 정보)", // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
        "  public_key BLOB NOT NULL,                     -- X25519 정적 공개 키 32바이트, RFC 7748 표기 (공개 정보) [R5 P-16]", // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
    ),
    (
        "  trust_state TEXT NOT NULL CHECK (trust_state IN ('self', 'trusted', 'revoked')),",
        "  trust_state TEXT NOT NULL CHECK (trust_state IN ('self', 'trusted', 'revoked', 'pending')),  -- [R5 P-27] 'pending' = 조이너가 ack 를 보낸 뒤 첫 연결 요청 성공 전 (PAIRING-SPEC §4.6 O-4)", // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
    ),
    (
        "  perm_peer_to_me TEXT NOT NULL DEFAULT 'none' CHECK (perm_peer_to_me IN ('none', 'view', 'control')),",
        "  perm_peer_to_me TEXT NOT NULL DEFAULT 'none' CHECK (perm_peer_to_me IN ('none', 'view', 'relay', 'control')),  -- [R5 P-21] 권한 3단계. 비교는 순위 none < view < relay < control 로만 한다(문자열 비교 금지)", // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
    ),
    (
        "  perm_me_to_peer TEXT NOT NULL DEFAULT 'none' CHECK (perm_me_to_peer IN ('none', 'view', 'control')),",
        "  perm_me_to_peer TEXT NOT NULL DEFAULT 'none' CHECK (perm_me_to_peer IN ('none', 'view', 'relay', 'control')),  -- [R5 P-21] 상대가 이 PC 에 준 단계(표시·경로 선택용 — 판정은 받는 쪽)", // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
    ),
    (
        "  last_msg_counter_in INTEGER NOT NULL DEFAULT 0  -- 재전송 방지: 이 값 이하의 카운터는 거부", // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
        "  last_msg_counter_in INTEGER NOT NULL DEFAULT 0,  -- 재전송 방지: 이 값 이하의 카운터는 거부\n  last_msg_counter_out INTEGER NOT NULL DEFAULT 0  -- [R5 P-9] 보내는 쪽 카운터: 보내기 전에 +1 해 커밋(재시작해도 줄지 않음). 페어링 성공 트랜잭션에서 in·out = 0", // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
    ),
];

/// v7 (R9-T1) = 03 §4.3 의 v1.2 변경 기록 테이블 2개 + 색인 3개 원문 그대로(F-24.8·F-24.11, K-87).
/// `setting_changes.batch_id`·`revert_batch_id` → `change_batches(id)` 이므로 묶음 테이블을 먼저 만든다.
pub const R9_TABLES: &[(&str, &[&str])] = &[
    (
        "change_batches",
        &[
            r##"CREATE TABLE change_batches (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  started_at_ms INTEGER NOT NULL,
  finished_at_ms INTEGER,                       -- NULL = 진행 중 또는 중단(다음 시작 때 확정 — F-24.8)
  origin TEXT NOT NULL CHECK (origin IN ('apply', 'revert', 'revert_all', 'reapply')),  -- reapply = 되돌려짐 알림의 [다시 적용] (F-37.2)
  actor TEXT NOT NULL DEFAULT 'user' CHECK (actor = 'user'),  -- 원격·자동·예약 실행 불가를 DB 에서도 막는다 (F-00.18, A16)
  item_count INTEGER NOT NULL DEFAULT 0,
  risk_item_count INTEGER NOT NULL DEFAULT 0,   -- 묶음 안 위험 등급 항목 수(경고 창에서 뺀 것 포함)
  risk_confirmed_count INTEGER NOT NULL DEFAULT 0,  -- 경고 창에서 [실행] 으로 확인된 위험 항목 수
  needs_elevation INTEGER NOT NULL CHECK (needs_elevation IN (0, 1)),
  elevation_result TEXT NOT NULL CHECK (elevation_result IN ('not_needed', 'granted', 'declined', 'helper_failed', 'helper_rejected', 'helper_unavailable', 'catalog_mismatch')),
  restore_point_result TEXT NOT NULL DEFAULT 'not_offered' CHECK (restore_point_result IN ('not_offered', 'created', 'declined', 'failed', 'unavailable')),
  catalog_version INTEGER NOT NULL,
  app_version TEXT NOT NULL,
  CHECK (needs_elevation = 1 OR elevation_result = 'not_needed')
);"##, // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
            r##"CREATE INDEX idx_change_batches_started ON change_batches(started_at_ms);"##,
        ],
    ),
    (
        "setting_changes",
        &[
            r##"CREATE TABLE setting_changes (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  batch_id INTEGER NOT NULL REFERENCES change_batches(id),
  catalog_key TEXT NOT NULL,                    -- 카탈로그 항목 키 (IF-12). 카탈로그 밖 키 금지
  catalog_version INTEGER NOT NULL,
  direction TEXT NOT NULL,                      -- 그 항목의 동작 방향 이름 (예: on/off/set/remove/disable_task) — 값 집합은 카탈로그가 정함
  target_ref TEXT,                              -- 동적 대상 식별자(시작 항목·작업·패키지 이름). 경로·SID·사용자 이름 금지 (F-24.18)
  scope TEXT NOT NULL CHECK (scope IN ('user', 'machine')),   -- 혼합 항목은 몫마다 1행
  grade TEXT NOT NULL CHECK (grade IN ('safe', 'caution', 'risk')),  -- 이 방향의 등급 (F-24.5)
  risk_reasons TEXT CHECK (risk_reasons IS NULL OR risk_reasons IN ('S', 'I', 'B', 'SI', 'SB', 'IB', 'SIB')),
  warned INTEGER NOT NULL DEFAULT 0 CHECK (warned IN (0, 1)),  -- 위험 경고 창에서 [실행] 으로 확인됨
  irreversible INTEGER NOT NULL DEFAULT 0 CHECK (irreversible IN (0, 1)),
  before_json TEXT,                             -- 바꾸기 전 값 (§4.1 변경 값 규약). NULL = 읽지 못함
  after_json TEXT NOT NULL,                     -- 바꿀 값
  verified_json TEXT,                           -- 적용 뒤 다시 읽은 값 (F-24.9). NULL = 아직 / 읽지 못함
  result TEXT NOT NULL DEFAULT 'pending' CHECK (result IN ('pending', 'ok', 'not_applied', 'unsupported_here', 'failed', 'declined', 'skipped', 'protected')),
  error_code TEXT,                              -- §5.1 코드 또는 OS 오류 번호 문자열. 경로·메시지 원문 금지
  state TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'applied', 'not_applied', 'reverted', 'reverted_by_windows', 'revert_failed', 'irreversible')),
  applied_at_ms INTEGER,
  reverted_at_ms INTEGER,
  revert_batch_id INTEGER REFERENCES change_batches(id),
  drift_detected_at_ms INTEGER,                 -- Windows 가 되돌린 것을 발견한 시각 (F-37.2)
  drift_dismissed INTEGER NOT NULL DEFAULT 0 CHECK (drift_dismissed IN (0, 1)),
  artifact_ref TEXT,                            -- 도우미 보관 칸 안 원본 이름(예약 작업 정의). 경로 아님 (§0.6 A14)
  CHECK (grade <> 'risk' OR warned = 1 OR result IN ('skipped', 'declined', 'pending')),  -- 경고 없이 실행된 위험 항목은 저장 자체가 거부된다 (F-00.17)
  CHECK (grade = 'risk' OR risk_reasons IS NULL),
  CHECK (irreversible = 0 OR grade = 'risk'),
  CHECK (result <> 'ok' OR verified_json IS NOT NULL)   -- 다시 읽지 않은 성공은 없다 (F-24.9)
);"##, // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
            r##"CREATE INDEX idx_setting_changes_batch ON setting_changes(batch_id);"##,
            r##"CREATE INDEX idx_setting_changes_state ON setting_changes(state, catalog_key);"##,
        ],
    ),
];

/// v7 (R9-T1b) 에서 **정의를 바꾸는** R3 테이블 2개 — 03 §4.3 v1.2 원문 그대로(F-35.2·F-35.3: `irreversible_delete`·`scope`·`grade`·
/// `delete_irreversible`·`risk_confirmed` 와 새 CHECK). 옛 정의는 [`R3_TABLES`] 에 그대로 남는다(v4 단계의 원문). 색인은 v4 가 만든 것을
/// 그대로 쓴다(v7 은 색인을 만들지 않는다 — `cleanup_items` 의 색인 문은 03 대조용으로 여기에 함께 둔다).
pub const R9_REDEFINED_TABLES: &[(&str, &[&str])] = &[
    (
        "cleanup_rules",
        &[
            r##"CREATE TABLE cleanup_rules (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  rule_key TEXT NOT NULL UNIQUE,
  category TEXT NOT NULL CHECK (category IN ('regenerable', 'cloud_local_copy', 'work_folder', 'reacquirable', 'large_file', 'system_info', 'unknown')),
  label_ko TEXT NOT NULL,
  explanation_ko TEXT NOT NULL,                 -- 비전문가가 읽는 설명
  path_pattern TEXT NOT NULL,
  kind TEXT NOT NULL CHECK (kind IN ('regenerable_delete', 'quarantine_move', 'info_only', 'irreversible_delete')),  -- [v1.2] irreversible_delete = 다시 생기지 않는 대상의 삭제(대조 K-01·K-07·K-08), 위험 I 경고 창 필수 (F-35.3)
  min_age_days INTEGER NOT NULL DEFAULT 0,
  builtin INTEGER NOT NULL CHECK (builtin IN (0, 1)),
  enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
  scope TEXT NOT NULL DEFAULT 'user' CHECK (scope IN ('user', 'machine')),            -- [v1.2] machine = 관리자 도우미가 실행 (F-35.2). 원격 정리 제외 조건 (F-00.18)
  grade TEXT NOT NULL DEFAULT 'safe' CHECK (grade IN ('safe', 'caution', 'risk')),   -- [v1.2] 입력서 §5 등급. 추천(미리 선택)은 grade='safe' 만 (F-35.2)
  CHECK (builtin = 1 OR kind <> 'regenerable_delete'),  -- 직접 삭제 권한은 내장 규칙 한정 (F-03.17)
  CHECK (builtin = 1 OR kind <> 'irreversible_delete'), -- [v1.2] 되돌릴 수 없는 삭제도 내장 규칙 한정
  CHECK (kind <> 'irreversible_delete' OR grade = 'risk')  -- [v1.2] 되돌릴 수 없는 삭제는 항상 위험 등급
);"##, // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
        ],
    ),
    (
        "cleanup_items",
        &[
            r##"CREATE TABLE cleanup_items (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  scan_id INTEGER NOT NULL REFERENCES cleanup_scans(id),
  rule_id INTEGER REFERENCES cleanup_rules(id),
  path TEXT NOT NULL,
  category TEXT NOT NULL CHECK (category IN ('regenerable', 'cloud_local_copy', 'work_folder', 'reacquirable', 'large_file', 'system_info', 'unknown')),
  size_bytes INTEGER NOT NULL,
  last_modified_at_ms INTEGER,
  proposed_action TEXT NOT NULL CHECK (proposed_action IN ('delete_regenerable', 'quarantine', 'online_only', 'info_only', 'delete_irreversible')),  -- [v1.2] delete_irreversible = irreversible_delete 규칙의 항목, recommended 는 항상 0
  recommended INTEGER NOT NULL DEFAULT 0 CHECK (recommended IN (0, 1)),
  selected INTEGER NOT NULL DEFAULT 0 CHECK (selected IN (0, 1)),
  explanation_ko TEXT,
  executed_action TEXT CHECK (executed_action IN ('deleted', 'quarantined', 'online_only')),
  executed_at_ms INTEGER,
  result TEXT CHECK (result IN ('ok', 'failed', 'skipped', 'changed_since_preview', 'refused_path', 'locked')),
  ledger_id INTEGER REFERENCES quarantine_ledger(id),
  error_detail TEXT,
  risk_confirmed INTEGER NOT NULL DEFAULT 0 CHECK (risk_confirmed IN (0, 1)),  -- [v1.2] 위험 I 경고 창에서 [실행] 을 따로 누른 항목 (F-35.3, F-00.17)
  CHECK (proposed_action <> 'delete_irreversible' OR executed_action IS NULL OR risk_confirmed = 1),  -- [v1.2] 경고 없이 지워진 되돌릴 수 없는 항목은 저장 자체가 거부된다
  CHECK (proposed_action <> 'delete_irreversible' OR recommended = 0)  -- [v1.2] 미리 선택 금지
);"##, // text-exempt: DB 스키마 SQL 속 주석(03 §4.3 원문 대조, 마이그레이션 위험 0)
            r##"CREATE INDEX idx_cleanup_items_scan ON cleanup_items(scan_id);"##,
        ],
    ),
];
