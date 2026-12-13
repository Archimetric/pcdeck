//! **시험 전용** 중단 주입 지점 — 저장공간 실행·격리·원장 (MASTERPLAN-R3 T3 행, 03 §8.4 "격리 이동 중단", R2 `modes/fault.rs`
//! 와 같은 꼴).
//!
//! 엔진은 각 경계에서 훅을 부르고, 훅이 `true` 를 돌려주면 그 자리에서 `Interrupted` 로 즉시 빠져나온다 — 그 뒤 기록은
//! 하나도 쓰지 않는다. 그래서 DB·파일에는 프로세스가 그 순간 죽었을 때와 같은 것만 남는다. 시험은 같은 DB 로 재시작 복구
//! (`exec::recover`)를 타고 "반쯤 상태 0" 을 확인한다. 실제 프로세스 종료가 필요한 시험은 훅 안에서 **시험 바이너리
//! 자신이** 끝난다(제품 코드에는 종료 호출이 없다). 운영 경로는 훅을 넣지 않는다(기본값 = 없음).

/// 경계 이름. `item` = `cleanup_items.id`, `ledger` = `quarantine_ledger.id`, `k` = 그 단계에서 처리한 파일 수(1부터).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FaultPoint {
    // ---- 실행(D-6)
    /// 의도(`executed_action`)를 모든 항목에 커밋한 직후, 토큰 소모 뒤, 첫 항목 전
    ExecRecorded,
    /// 항목 동작 직전(재검증 끝, OS 변경 전)
    BeforeItemAction(i64),
    /// 직접 삭제 중 k번째 파일을 지운 뒤
    DuringRegenerableRemove(i64, u64),
    /// 항목의 OS 호출이 끝났고 결과를 아직 기록하지 않음
    AfterItemOs(i64),
    // ---- 격리 이동(D-8)
    /// `moving` 행 커밋 직후(사이드카·이동 전)
    LedgerMovingCommitted(i64),
    /// 사이드카를 쓴 뒤, 이동 전
    AfterSidecar(i64),
    /// 같은 볼륨 이름 바꾸기 OS 호출 뒤, 기록 전
    AfterRenameOs(i64),
    /// **오류 주입(중단 아님)**: 같은 볼륨 이름 바꾸기 뒤 격리본 해시 — 훅이 `true` 면 그 해시가 읽기 오류(접근 거부)로 실패한
    /// 것으로 한다(격리 이동과 재시작 복구 둘 다). 멈추지 않고 실패 처리 경로를 그대로 탄다.
    HashAfterRename(i64),
    /// 다른 볼륨 복사 중 k번째 파일 뒤
    DuringCopy(i64, u64),
    /// 복사가 끝나고 해시 확인 뒤, `verified` 기록 전
    AfterHash(i64),
    /// `verified` 커밋 직후, 원본 제거 전
    AfterVerified(i64),
    /// 원본 제거 중 k번째 파일 뒤
    DuringSourceRemove(i64, u64),
    /// 원본 제거 OS 호출이 끝났고 `source_removed` 기록 전
    AfterSourceRemoveOs(i64),
    // ---- 복원(F-03.9)
    /// 복원 의도(`restoring` + `restore_path`) 커밋 직후
    RestoreIntentCommitted(i64),
    /// 복원 복사 중 k번째 파일 뒤
    DuringRestoreCopy(i64, u64),
    /// 복원 이동·복사 OS 호출 뒤(격리본 제거 전), 기록 전
    AfterRestoreOs(i64),
    /// 복원 뒤 격리본 제거 중 k번째 파일 뒤
    DuringRestoreCleanup(i64, u64),
    // ---- 영구 비우기(F-03.10)
    /// 비우기 의도(`purging`) 커밋 직후
    PurgeIntentCommitted(i64),
    /// 비우기 중 k번째 파일 뒤
    DuringPurge(i64, u64),
    /// 비우기 OS 호출 뒤, `purged` 기록 전
    AfterPurgeOs(i64),
}

/// `true` = 여기서 중단(오류 주입 지점 `HashAfterRename` 은 그 자리의 실패).
pub type FaultHook = Box<dyn Fn(FaultPoint) -> bool + Send + Sync>;

/// 훅이 있으면 부르고, 중단이면 `true`.
pub fn hit(hook: Option<&FaultHook>, p: FaultPoint) -> bool {
    hook.is_some_and(|h| h(p))
}
