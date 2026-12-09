"""측정 표본에서 요약 JSON 과 판정을 만든다 (순수 계산 - Win32 없음).

판정 기준은 03 §6.4 / 04 §5.1 그대로:
  M ≤ 0.7×B           합격 (B = 상한, 기본 100 MiB 이면 70 MiB)
  0.7×B < M ≤ B       회색 (제품 소유자 결재)
  M > B               불합격
함께 보는 값(04 §5.1): Private Bytes ≤ 200 MiB, 대시보드를 열었다 닫은 5분 뒤 합계 ≤ 닫기 전 + 20 MiB.

GB 표기는 2^30 바이트(GiB) 기준이다. Windows 작업 관리자의 'GB' 와 같다.

완전한 표본만 판정에 쓴다 (R2-T0, R1 하네스 결함 5): 대시보드를 닫는 순간 종료 중인 웹뷰 표본(exited/gone)은 '부분 표본'이라
유휴 값·닫은 뒤 값·열림 최대·마지막 60초 통계에서 제외하고, 단계 마지막 표본이 부분이면 같은 단계의 직전 완전 표본으로 대신한다
(pick_mark). usable=false 는 '판정에 쓸 완전한 표본이 없을 때'(또는 살아 있는 프로세스를 계속 못 읽을 때)만이다.
"""

import statistics

MIB = 1024 * 1024
GIB = 1024 ** 3


def size(nbytes):
    """바이트 -> MiB 와 GB 병기 (사람이 읽는 문장은 GB 먼저)."""
    mib, gb = nbytes / MIB, nbytes / GIB
    return {"bytes": nbytes, "mib": round(mib, 2), "gb": round(gb, 4),
            "text": f"{gb:.2f} GB ({mib:.0f} MiB)"}


def classify(nbytes, limit_mib):
    mib = nbytes / MIB
    if mib <= 0.7 * limit_mib:
        return "pass"
    return "gray" if mib <= limit_mib else "fail"


def pick_mark(samples, phase, final):
    """단계의 판정 표본. final(단계 마지막 표본)이 완전하면 그대로, 부분이면 같은 단계의 가장 최근 완전 표본.
    반환: (표본, 대체했는가). 완전한 표본이 단계에 하나도 없으면 final 그대로(→ 요약이 usable=false 로 표시)."""
    if final is None or final.complete:
        return final, False
    for s in reversed([x for x in samples if x.phase == phase]):
        if s.complete:
            return s, True
    return final, False


def point(sample):
    if sample is None:
        return None
    return {"t_s": round(sample.t_s, 1), "proc_count": sample.proc_count,
            "incomplete": bool(sample.incomplete), "complete": sample.complete,
            "private_ws": size(sample.private_ws), "private_bytes": size(sample.private_bytes)}


def window_stats(samples, phase, last_seconds=60):
    """한 단계의 마지막 last_seconds 초 안 표본의 Private WS 중앙값·최댓값."""
    inside = [s for s in samples if s.phase == phase and s.complete]
    if not inside:
        return None
    end = inside[-1].t_s
    tail = [s.private_ws for s in inside if s.t_s >= end - last_seconds]
    return {"window_s": last_seconds, "n": len(tail),
            "median": size(int(statistics.median(tail))), "max": size(max(tail))}


def summarize(samples, marks, params, events):
    """marks: idle_final / dash_peak / after_close_final (Sample 또는 None). params: dict."""
    limit, commit_limit = params["limit_mib"], params["commit_limit_mib"]
    idle, after = marks.get("idle_final"), marks.get("after_close_final")
    out = {
        "tool": "memmeter", "version": 1, "params": params,
        "definition": {
            "m": "대상 프로세스 트리(자식·손자 포함) 전체의 Private Working Set 합 (03 §6.4)",
            "private_ws": "QueryWorkingSet 의 Shared 비트 0 페이지 x 4096 바이트",
            "private_bytes": "PROCESS_MEMORY_COUNTERS_EX.PrivateUsage 합 (커밋 차지)",
            "gb": "GB = 2^30 바이트 (GiB)"},
        "samples": len(samples), "events": events,
        "m_idle": point(idle), "idle_last_60s": window_stats(samples, "idle"),
        "dashboard_peak": point(marks.get("dash_peak")), "m_after_close": point(after),
        "incomplete_any": any(s.incomplete for s in samples),
        "partial_exit_samples": sum(1 for s in samples if s.partial_exit),
        "exited_total": sum(s.exited for s in samples),
    }
    verdict = {"limit_mib": limit, "pass_mib": round(0.7 * limit, 1), "commit_limit_mib": commit_limit}
    if idle:
        verdict["private_ws"] = classify(idle.private_ws, limit)
        verdict["private_bytes_ok"] = idle.private_bytes / MIB <= commit_limit
    if idle and after:
        delta = after.private_ws - idle.private_ws
        out["after_close_delta"] = size(abs(delta))
        out["after_close_delta"]["sign"] = "+" if delta >= 0 else "-"
        verdict["after_close_ok"] = delta / MIB <= 20
    # 판정에 쓰는 표본(유휴·닫은 뒤)이 완전해야 한다. 중간의 부분 표본(종료 중 프로세스)은 usable 에 영향 없음.
    verdict["usable"] = bool(idle) and idle.complete and (after is None or after.complete)
    out["verdict"] = verdict
    return out
