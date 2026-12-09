# R3-T7a — 저장공간 코어 수락 시험 대응표 (AC → 시험 이름)

범위: 저장공간 코어(IF-09 계층: `ipc::storage::handler::handle` + `StorageService`, 화면이 쓰는 명령 경로). 시험 파일은
`crates/pcdeck-core/tests/storage_ac_*.rs`(공용 도우미 `storage_ac_support.rs`). 모든 파일 작업은 `%TEMP%\pcdeck-r3\<실행ID>\` 시험 트리
(주입 루트, 보관함도 트리 안 `vault`)에서만 한다. 시험은 아무것도 지우거나 옮기지 않는다 — 지우기·옮기기는 시험 대상인 제품 기능만 한다.
실행: `CARGO_TARGET_DIR=target/r3-t7 cargo test -p pcdeck-core --test "storage_ac*" -j 2` (결함 재현은 `-- --ignored`).

## 1. AC → 시험 이름

| AC | 시험 이름 (파일) | 무엇을 본다 |
|---|---|---|
| AC-11 | `ac11_same_drive_notice_on_every_quarantine_item` (core) | 격리 항목마다 "이 이동은 공간을 즉시 늘리지 않습니다"(AC 문장 그대로 비교), 직접 삭제 항목엔 없음, 합계·실행 결과의 즉시 확보 0, 다른 드라이브 보관함이면 문구 없음(미리보기만) |
| AC-12 | `ac12_changed_after_preview_is_skipped_rest_proceeds` (core) | 크기·시각만·새 파일·파일 항목 4가지 바뀜 → `changed_since_preview`, 대조군 정상 삭제, 10분 만료 거부는 파일·DB 변화 0 |
| AC-12 | `ac12_changed_after_preview_quarantine_items_are_skipped_too` (core) | 격리 항목(빌드 산출물)도 바뀌면 `changed_since_preview`·옮겨지지 않음, 같은 토큰의 안 바뀐 격리 항목은 격리됨 |
| AC-12 · §8.4 재검증 | `ac12_s84_revalidation_deleted_or_replaced_by_junction_after_preview` (core) | 미리보기 뒤 삭제됨 / 그 자리에 외부 정션 → 건너뜀·거부, 정션 대상 불변 |
| AC-12 · §8.4 재검증 | `ac12_s84_junction_appearing_inside_item_after_revalidation_is_never_followed` (core) | 재검증 뒤 동작 중 항목 안에 정션이 생겨도(훅이 그 자리에서 만듦) 따라가지 않음 — 직접 삭제·격리 둘 다 |
| AC-13 | `ac13_outside_root_and_external_junction_items_are_refused_targets_untouched` (core) | 루트 밖·정션 자신/너머·`..`·ADS·UNC·접두만 같은 형제·규칙 밖·프로필/`%TEMP%` 자신·없는 경로 13종 × (직접 삭제·격리) → 거부, 트리 전체 스냅샷 불변, 원장 0 |
| AC-13 | `ac13_rule_forged_items_with_consistent_measurements_are_refused_by_the_rules_alone` (core) | 스캔 값을 그대로 둔 직접 삭제 위조(규칙 6종 × 규칙 밖 항목 4) → 거부 사유가 규칙·경로 판정뿐임(`refused_path`) |
| AC-35 | `ac35_forged_quarantine_rows_are_at_worst_reversible_and_never_deleted` (core) | 격리로 위조한 행의 현재 거동 고정: 직접 삭제 없음, 격리됐다면 원장·해시 온전·복원 가능 (결함 4 참고) |
| AC-13 · §8.4 정션·심볼릭 | `ac13_s84_links_in_scan_are_not_selectable_and_not_followed` (core) | 정션 자신/품은 항목 = 선택 불가·크기 0·미리보기 거부·위조해도 불변. 심볼릭 링크는 권한 없으면 "실제 미시험" |
| AC-13 · §8.4 긴 경로·한글·읽기 전용 | `ac13_s84_long_korean_and_readonly_paths_are_handled_safely` (core) | 300자·1,000자 한글 경로, 읽기 전용 파일(경로 속·단독) — 크기 정확, 끝까지 삭제, 고르지 않은 폴더 불변 |
| AC-13 · §8.4 `..`·UNC·ADS | `ac13_s84_scan_folder_requests_with_unsafe_roots_are_refused` (core) | 폴더 범위 요청 10종 → `INVALID_REQUEST`, 스캔 행·잠금 남지 않음 |
| AC-13 | `ac13_probe_vault_inside_the_item_being_quarantined_is_refused` (probe) | 보관함이 프로젝트 안일 때 그 프로젝트 격리 거부 |
| AC-14 | `ac14_file_and_folder_round_trip_both_methods_never_overwrite` (vault) | 파일 1·폴더 1 × (이름 바꾸기 · 복사 방식) × (원위치 빔 · 점유) → 해시 동일, 덮어쓰기 0, `이름 (복원 1)` |
| AC-14 | `ac14_large_sparse_file_round_trip_through_the_real_scan_path` (vault) | 실제 스캔 경로(⑦ 큰 파일, 희소 1 GiB+4 KiB) 격리·복원 |
| AC-14 · §8.4 원장 이름 충돌 | `ac14_s84_ledger_name_collisions_never_overwrite_or_mix` (vault) | 같은 이름 원본 둘 같은 날 격리, `(복원 1)` 점유 → `(복원 2)`, 폴더 자리를 파일이 점유 |
| AC-14 · §8.4 원장 | `ac14_s84_restore_treats_a_junction_at_the_original_path_as_occupied` (vault) | 원위치의 외부 정션 = 점유, 새 이름에 복원, 정션 대상 불변 |
| AC-14 · D-8 | `ac14_crash_every_quarantine_boundary_inside_a_two_item_execute` (crash) | 실행 안 격리 경계 12가지 → 재시작 → 손실 0 / 장부=실제 / 뒤 항목 무손상 / 멱등 |
| AC-14 · D-8 | `ac14_crash_before_move_boundaries_leave_no_dead_end_the_same_item_can_be_run_again` (crash) | 이동 전·복사 중단 뒤 같은 항목을 다시 격리하면 성공 |
| AC-14 · D-8 | `ac14_crash_every_restore_boundary_then_restart_then_restore_again` (crash) | 복원 경계 6가지 × 원위치(빔·점유) → 재시작 → 다시 복원하면 끝까지 |
| AC-14 · D-8 | `ac14_d8_undecidable_rows_are_shown_as_ledger_mismatch_and_never_auto_fixed` (crash) | D-8 표의 판정 불가 3줄 → `unresolved`/`source_remove_partial` 표시만, 파일 불변 |
| AC-15 | `ac15_retention_badge_only_and_purge_needs_the_confirm_text` (vault) | 보존 1분 → 배지만(보관함·원장 불변), 잘못된 문구 5종 거부, 올바른 문구만 삭제, 토큰 1회용 |
| AC-15 | `ac15_default_retention_is_thirty_days_and_nothing_is_ever_removed_by_time` (vault) | 29일 배지 없음 · 31/400일 배지만 · 예약 점검이 돌아도 삭제 0 |
| AC-15 · D-8 | `ac15_crash_every_purge_boundary_then_restart_then_purge_again` (crash) | 비우기 경계 3가지 × 2행 → 재시작 → 다시 비우기 → `purged` |
| AC-15 · §8.4 | `ac15_s84_junction_inside_the_vault_copy_is_never_followed_by_restore_or_purge` (vault) | 보관함 사본 안 정션 → 복원 거부, 비우기는 정션 너머를 지우지 않음(`purge_partial` 표시) |
| AC-16 | `ac16_three_injections_are_reported_and_nothing_is_fixed_automatically` (vault) | 원장 행 삭제 · 격리본 실제 없어짐 · 같은 크기·시각 내용 변조 → 불일치 3종 보고, 보관함·원장·항목 표 자동 변경 0 (화면 점검·예약 점검 둘 다), 불일치 행은 복원 거부 |
| AC-18 (주입) | `ac18_crash_in_the_middle_of_cloud_apply_leaves_a_row_the_next_start_closes` (crash) | 적용 중 끊김 → `requested` 행 + 예약 → 다음 시작이 닫음, 파일 내용 불변, 잠금 해제 |
| AC-18 (주입) | `ac18_crash_after_cloud_item_os_call_inside_execute` (crash) | 실행 안 온라인 전용 항목의 `AfterItemOs` 중단 → 항목 `failed`+`interrupted`, 행은 다음 시작에 재어짐 |
| AC-35 | `ac35_only_builtin_direct_delete_rules_can_delete_everything_else_is_refused_or_quarantined` (rules) | 규칙에 안 맞는 파일 · `quarantine_move` 규칙 항목(사용자 규칙·모델·작업 폴더·빌드 산출물) 직접 삭제 위조 4규칙 × 6항목 → 거부·불변, 정상 경로는 격리(복원 가능), 비내장 직접 삭제 규칙 삽입·변경은 제약 위반 |
| AC-35 · D-5 | `ac35_d5_forged_db_rule_rows_do_not_widen_direct_delete` (rules) | DB에 내장 직접 삭제 행 삽입·내장 행 변조 5종 → 직접 삭제 범위 불변, 시작이 내장 행을 상수로 되돌림 |
| AC-35 | `ac35_probe_forged_delete_of_a_vault_payload_inside_allowed_roots_is_refused` (probe) | 허용 루트 안 보관함의 격리본을 직접 삭제로 위조 → 거부 |
| AC-36 | `ac36_recommended_is_direct_delete_items_and_verified_cloud_only` (rules) | 추천 = 직접 삭제 항목 + verified 클라우드 정확히 3개, 격리 규칙·experimental·너무 새 항목 추천 0, (분류, 처분) 짝 검사, DB 칸과 일치 |
| AC-43 (주입) | `ac43_injected_detach_is_not_a_mismatch_and_reattach_restores` (vault) | 분리 = 불일치 0·`ledger_mismatch` 0·분리 알림 info·복원/비우기 `VOLUME_DETACHED`, 재연결 시 복원. **실제 USB 는 T8 (T-1)** |
| AC-47 | `ac47_k49_temp_claude_shaped_folder_is_never_listed_or_deleted` (rules) | `%TEMP%\claude` 모양(최상위 5일 전 + 열려 있는 새 하위 파일): 목록에 없음·위조해도 불변 |
| AC-47 | `ac47_k49_recent_child_and_locked_child_skip_the_whole_folder` (rules) | 최상위 오래됨+새 하위 = 선택 불가·위조 거부, 3일 안 파일 건너뜀, 잠긴 하위 → 폴더 통째로 `locked`(형제 불변), 잠금 해제 뒤 정상 삭제 |
| AC-47 | `ac47_cloud_root_inside_and_git_inside_are_never_directly_deleted` (rules) | 클라우드 루트 안(임시 이름 폴더·파일·빌드 폴더)·루트 자신·`.git` 임시 폴더 직접 삭제 위조 거부, `.git` 폴더는 격리로만(내용 온전·복원 가능) |
| AC-47 · 실행 | `ac47_crash_every_direct_delete_boundary_inside_a_three_item_execute` (crash) | 직접 삭제 경계 4가지 × 3항목 → 앞 항목 `ok`, 끊긴/뒤 항목 `failed`+`interrupted`, 뒤 항목 무손상, 반쯤 지워진 폴더 3일 선택 불가(정상) 후 정리 |
| AC-65 | `ac65_every_job_kind_blocks_all_mutating_commands_with_zero_change` (busy) | 작업 6종이 잠금을 쥔 동안 변경 명령 6종(스캔 2범위·실행·복원·비우기·온라인 전용) + 화면 점검 + 미리보기 모두 `BUSY`, 파일 스냅샷·DB 표 전체 불변, 읽기 명령은 응답, BUSY 는 토큰 미소모 |
| AC-65 | `ac65_after_a_killed_run_the_next_start_accepts_every_command_no_disk_latch` (busy) | ③ 프로세스 종료 대역: 중단된 실행이 DB에 남은 채 새 서비스 시작 → 디스크 래치 없음, 모든 요청 수락 |
| AC-65 | `ac65_cancel_releases_the_lock_and_leaves_no_running_scan_row` (busy) | ② 취소 → 잠금 해제, `running` 행 없음, 다음 스캔 수락 (① 끝남은 매트릭스 시험의 `drop(guard)`) |

AC-17(클라우드 0개 → 화면 접근성 트리)은 화면(DOM) 시험이라 이 문서의 범위 밖(R3-T5 `tests/r3/dash_*`). IF-09 쪽 사실(`cloud.roots` 빈 배열)은 `storage_ipc.rs`
`screen_commands_full_round_trip` 가 본다. AC-18 의 실제 OneDrive 판은 T-2(T8). AC-43 의 실제 분리는 T-1(T8).

## 2. 중단 경계 대조표 (FaultPoint 19종 + 클라우드)

`storage_crash.rs`(T3, 엔진 수준 · 단일 항목)와 이 문서의 시험(IF-09 수준 · 재시작 순서 · 다항목)을 경계별로 대조. "T3" = 기존 이미 있음, "T7a" = 이번에 추가.

| 경계 | T3 `storage_crash.rs` | T7a (IF-09, `storage_ac_crash.rs`) |
|---|---|---|
| ExecRecorded | 있음 (1항목) | 추가 — 격리 2항목·직접 삭제 3항목 |
| BeforeItemAction | 있음 (1항목) | 추가 — 격리 2항목·직접 삭제 3항목(2번째에서) |
| DuringRegenerableRemove(·,k) | 있음 (k=1, 1항목) | 추가 — 3항목 중 2번째, 재시작 뒤 3일 선택 불가·정리 |
| AfterItemOs | 있음 (1항목) | 추가 — 직접 삭제 3항목 중 2번째 + 온라인 전용 항목 |
| LedgerMovingCommitted · AfterSidecar | 있음 (이름 바꾸기·복사) | 추가 — IF-09 실행 안, 재실행 가능 확인 |
| AfterRenameOs | 있음 | 추가 — IF-09 실행 안 |
| DuringCopy(·,2) · AfterHash | 있음 | 추가 — IF-09 실행 안, 재실행 가능 확인(DuringCopy) |
| AfterVerified · DuringSourceRemove(·,2) · AfterSourceRemoveOs | 있음 (AfterVerified 는 실행 안 1건 포함) | 추가 — IF-09 실행 안 전부 |
| RestoreIntentCommitted | 있음 (이름 바꾸기) | 추가 — 복사 방식 + 원위치 점유 |
| DuringRestoreCopy · AfterRestoreOs · DuringRestoreCleanup | 있음 | 추가 — 원위치 점유(새 이름) 변형, 재시작 뒤 다시 복원 |
| PurgeIntentCommitted · DuringPurge · AfterPurgeOs | 있음 (1행) | 추가 — 2행 동시 비우기, 시작도 못 한 행의 격리본 온전, 재시작 뒤 다시 비우기 |
| 클라우드 적용 (FaultPoint 없음) | 없음 | 추가 — 주입 속성 계층의 3번째 쓰기에서 패닉(= 프로세스 종료 대역) → 재시작 |
| D-8 판정 불가 3줄 | 없음 | 추가 — DB 상태 편집으로 재현 (`unresolved` ×2 · `source_remove_partial`) |

추가 불변식(모든 경계 공통, `assert_no_half_state`): 결과 없는 실행 의도 0 · `moving`/`restoring`/`purging` 잔류 0 · `verified` 는 원본 일부 남음 표시 동반 ·
원본의 모든 파일이 원위치·보관함·복원 위치 중 한 곳에 같은 해시로 존재 · 장부 상태가 실제와 일치 · 불일치 메모는 `quarantine.check` 와 알림으로 보임 ·
두 번째 시작은 DB·파일을 바꾸지 않음(멱등).

**범위 밖(T7b)**: 실제 프로세스 재시작(여기서 "재시작" = 같은 데이터 폴더·DB 로 새 `StorageService` 를 만들어 `startup` 호출). 시험 훅은 시험 바이너리 자신이 그 자리에서 엔진을 멈추게 하는 방식이며
프로세스 강제 종료는 쓰지 않았다.

## 3. 실제 미시험

| 항목 | 이유 | 대체 |
|---|---|---|
| 다른 볼륨으로의 실제 격리 이동·복원 (AC-14 "다른 볼륨") | 시험 트리 밖 드라이브에 쓰지 않음(RG5) | `force_copy`(복사 → 해시 → 확인된 원본 제거) 주입으로 같은 코드 경로 시험. 미리보기의 `same_volume=false`/문구 없음은 이 PC 의 다른 고정 드라이브를 **보관함 설정값(시험 DB)으로만** 지정해 확인(그 드라이브에 아무것도 만들지 않음 — 시험이 존재 여부 단언) |
| 실제 심볼릭 링크 (§8.4) | 이 계정에 권한 없음(1314) — 시험이 만들기 시도 후 "실제 미시험" 출력 | 가짜 열거 계층 시험(`storage_scan.rs`)이 따로 있음. 정션은 실제로 시험 |
| 실제 USB 분리·재연결·드라이브 문자 변경 (AC-43) | T-1 결재 = T8 에서 개발자가 직접 | 볼륨 id 주입 시험 |
| 실제 OneDrive (AC-18) | T-2 결재 = T8 | 주입 속성 계층 + 실제 파일 읽기 |
| 실제 프로세스 재시작 | T7b | 새 서비스 + `startup` |
| FAT/exFAT 대체 삭제 경로 · 항목 루트 자체의 정션 교체(T3 미시험 목록) | 이 PC 시험 트리는 NTFS. 항목 루트 정션 교체는 **제품이 비운 자리**에 정션을 놓는 방식으로 시험함(`ac12_s84_revalidation…`) | — |
| 원격 정리에서 `user_temp` 제외 (AC-47 마지막 문장) | R5b 범위 — 이번엔 `requested_by_device_id` 가 항상 NULL 임만 확인(AC-36 시험) | — |

## 4. 찾은 제품 결함 — **2026-11-12 R3-D3~D6 으로 전부 수정**, 재현 시험은 ignore 해제 후 통과(회귀 시험으로 유지)

| # | 시험 이름 | 요약 |
|---|---|---|
| 1 | `ac13_defect_restore_creates_directories_through_a_junction_before_checking_it` (probe) | 복원이 재분석 지점 검사 **전에** `create_dir_all` → 정션 너머에 빈 폴더 생성 |
| 2 | `ac16_defect_quarantined_item_larger_than_the_daily_budget_is_never_hash_checked` (probe) · `ac16_defect_tampered_large_file_over_one_gib_passes_the_daily_check` (probe) | 하루 해시 몫(1 GiB)보다 큰 격리본은 돌아가며 하는 해시 점검에서 영영 빠짐 — 1 GiB 넘는 큰 파일 변조 미검출 |
| 3 | `ac18_defect_cloud_row_cut_mid_apply_is_closed_with_a_false_no_effect` (crash) | 적용 중 끊긴 클라우드 행은 `bytes_before` 가 비어 재측정이 거짓 "효과 없음" 으로 닫음 |
| 4 | `ac35_defect_forged_quarantine_row_moves_a_folder_no_rule_matches` (probe) | **설계 확인 필요(낮음)** — 격리의 규칙 재일치가 행의 `rule_id` 만 믿어, 위조한 격리 행이 규칙에 안 맞는 허용 루트 안 폴더를 보관함으로 옮긴다(되돌릴 수 있음·원장 있음·직접 삭제 아님). 현재 거동의 안전 성질은 `ac35_forged_quarantine_rows_are_at_worst_reversible_and_never_deleted` (core) 가 고정 |
