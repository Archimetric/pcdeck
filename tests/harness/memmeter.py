"""프로세스 트리 메모리 측정기 (S-1) - Private Working Set / Private Bytes 합계를 N초 간격으로 기록.

시나리오 (03 §6.4):
  대기(대상이 뜰 때까지) -> 유휴 idle_seconds(기본 600) -> [대시보드 열기 신호 -> 닫기 신호]
  -> 닫은 뒤 after_close_seconds(기본 300) 대기 후 재측정
대시보드 신호 --dashboard:
  auto    $PCDECK_HOME/control/dashboard.txt 에 'open' / 'close' 를 쓴다 (스켈레톤이 이 파일을 감시)
  manual  콘솔에서 사람이 열고 닫고 Enter
  none    대시보드 단계 생략 (유휴 값만)

예) python memmeter.py --name pcdeck-skeleton.exe --label tauri-1 --dashboard auto
    python memmeter.py --pid 1234 --idle-seconds 5 --dashboard none --wait-start 0   (빠른 확인)
종료 코드: 0 완료, 2 PCDECK_HOME 거부, 3 대상이 안 뜸/중간에 사라짐, 4 격리 위반
"""

import argparse
import datetime
import json
import os
import sys
import time

if __package__ in (None, ""):  # `python -I tests/harness/<이름>.py` 직접 실행 - README "실행 방법" 참고
    # -I 는 cwd·스크립트 폴더를 sys.path 에 넣지 않는다. cwd 가 아니라 '이 파일 위치에서 계산한' 저장소 루트만 명시 추가.
    sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))

from tests.harness import memsample
from tests.harness import memsummary
from tests.harness.isolation_check import IsolationGuard
from tests.harness.pcdeck_env import require_pcdeck_home, setup_utf8
from tests.harness.proctree import TreeTracker

EXIT_TARGET, EXIT_ISOLATION = 3, 4
EXIT_GRACE_S = 30  # 대상이 이 시간 넘게 사라져 있으면 중단


class TargetExited(Exception):
    pass


class Meter:
    def __init__(self, tracker, log, interval):
        self.tracker, self.log, self.interval = tracker, log, interval
        self.t0 = time.monotonic()
        self.samples, self.events = [], []
        self.gone_since = None
        self.substituted = []

    def event(self, message):
        self.events.append({"t_s": round(time.monotonic() - self.t0, 1), "event": message})
        print(f"  [이벤트] {message}")

    def sample(self, phase, check_exit=True):
        s = memsample.take_sample(self.tracker, phase, self.t0)
        self.log.write(s)
        self.samples.append(s)
        now = time.monotonic()
        if s.proc_count == 0:
            if self.gone_since is None:
                self.gone_since = now
                self.event("대상 프로세스 트리가 비어 있음")
            if check_exit and now - self.gone_since > EXIT_GRACE_S:
                raise TargetExited(f"대상이 {EXIT_GRACE_S}초 넘게 없음")
        elif self.gone_since is not None:
            self.event("대상 프로세스가 다시 나타남")
            self.gone_since = None
        return s

    def mark(self, phase, final):
        """단계 마지막 표본이 부분 표본(종료 중 프로세스)이면 같은 단계의 직전 완전 표본으로 대신한다."""
        s, substituted = memsummary.pick_mark(self.samples, phase, final)
        if substituted:
            self.substituted.append(phase)
            self.event(f"{phase} 단계 마지막 표본이 부분 표본(종료 중 프로세스 {final.exited + final.gone}개) - "
                       f"t={s.t_s:.0f}s 의 완전한 표본으로 대신함")
        elif not s.complete:
            self.event(f"{phase} 단계에 완전한 표본이 없음 - 판정 불가(usable=false)")
        return s

    def run_phase(self, phase, seconds):
        """seconds 동안 interval 간격으로 표본을 모으고, 끝 시각의 표본을 돌려준다."""
        start = time.monotonic()
        k = 0
        while True:
            s = self.sample(phase)
            if time.monotonic() >= start + seconds:
                return s
            k += 1
            time.sleep(max(0.0, min(start + k * self.interval, start + seconds) - time.monotonic()))

    def wait_for_start(self, seconds):
        deadline = time.monotonic() + seconds
        while True:
            s = self.sample("wait", check_exit=False)
            if s.proc_count:
                self.event(f"대상 감지: 프로세스 {s.proc_count}개")
                self.gone_since = None
                return
            if time.monotonic() >= deadline:
                raise TargetExited(f"{seconds}초 안에 대상이 뜨지 않음")
            time.sleep(1.0)


def write_signal(home, text):
    control = home / "control"
    control.mkdir(parents=True, exist_ok=True)
    tmp = control / "dashboard.txt.tmp"
    tmp.write_text(text, encoding="utf-8")
    os.replace(tmp, control / "dashboard.txt")  # 감시자가 쓰다 만 파일을 읽지 않게 원자적으로 교체


def dashboard_step(mode, home, text, prompt):
    if mode == "auto":
        write_signal(home, text)
    elif mode == "manual":
        input(f"  >> {prompt} 후 Enter: ")


def run_scenario(meter, args, home):
    marks = {}
    meter.wait_for_start(args.wait_start)
    print(f"유휴 {args.idle_seconds}초 측정 중 ...")
    marks["idle_final"] = meter.mark("idle", meter.run_phase("idle", args.idle_seconds))
    if args.dashboard != "none":
        dashboard_step(args.dashboard, home, "open", "대시보드를 여세요")
        meter.event("대시보드 열기 신호")
        peak = meter.run_phase("dashboard_open", args.dashboard_open_seconds)
        opened = [s for s in meter.samples if s.phase == "dashboard_open"]
        marks["dash_peak"] = max([s for s in opened if s.complete] or opened, key=lambda s: s.private_ws, default=peak)
        dashboard_step(args.dashboard, home, "close", "대시보드를 닫으세요")
        meter.event("대시보드 닫기 신호")
        print(f"닫은 뒤 {args.after_close_seconds}초 대기 후 재측정 ...")
        marks["after_close_final"] = meter.mark("after_close", meter.run_phase("after_close", args.after_close_seconds))
    return marks


def build_parser():
    ap = argparse.ArgumentParser(description="프로세스 트리 메모리 측정 (Private WS / Private Bytes)")
    tgt = ap.add_mutually_exclusive_group(required=True)
    tgt.add_argument("--pid", type=int)
    tgt.add_argument("--name", help="실행 파일 이름 (예: pcdeck.exe). 이 하네스 자신은 제외")
    ap.add_argument("--label", default="run")
    ap.add_argument("--interval", type=float, default=5.0, help="표본 간격(초)")
    ap.add_argument("--wait-start", type=float, default=120, help="대상이 뜰 때까지 기다릴 최대 초")
    ap.add_argument("--idle-seconds", type=float, default=600)
    ap.add_argument("--dashboard", choices=("auto", "manual", "none"), default="auto")
    ap.add_argument("--dashboard-open-seconds", type=float, default=30)
    ap.add_argument("--after-close-seconds", type=float, default=300)
    ap.add_argument("--limit-mib", type=float, default=100, help="상한 B (F-D2 결재: 100 MiB 고정)")
    ap.add_argument("--commit-limit-mib", type=float, default=200)
    ap.add_argument("--out-dir", default=None, help="기본: $PCDECK_HOME/measurements")
    return ap


def main(argv=None):
    setup_utf8()
    args = build_parser().parse_args(argv)
    home = require_pcdeck_home()
    out_dir = args.out_dir or str(home / "measurements")
    stamp = datetime.datetime.now().strftime("%Y%m%d-%H%M%S")
    prefix = f"memmeter-{args.label}-{stamp}"
    guard = IsolationGuard(report_dir=out_dir)
    guard.begin()
    log = memsample.SampleLog(out_dir, prefix)
    tracker = TreeTracker(pid=args.pid, exe_name=args.name, exclude_pids=[os.getpid()])
    meter, marks, code = Meter(tracker, log, args.interval), {}, 0
    try:
        marks = run_scenario(meter, args, home)
    except TargetExited as exc:
        meter.event(f"중단: {exc}")
        code = EXIT_TARGET
    except KeyboardInterrupt:
        meter.event("사용자가 중단(Ctrl+C)")
        code = EXIT_TARGET
    finally:
        log.close()
    params = {k: getattr(args, k) for k in ("label", "interval", "idle_seconds", "dashboard",
                                           "dashboard_open_seconds", "after_close_seconds",
                                           "limit_mib", "commit_limit_mib")}
    params["target"] = {"pid": args.pid} if args.pid else {"name": args.name}
    summary = memsummary.summarize(meter.samples, marks, params, meter.events)
    summary["aborted"] = code == EXIT_TARGET
    summary["marks_substituted"] = meter.substituted
    path = os.path.join(out_dir, f"{prefix}-summary.json")
    with open(path, "w", encoding="utf-8") as fh:
        json.dump(summary, fh, ensure_ascii=False, indent=2)
    if marks.get("idle_final"):
        v = summary["verdict"]
        print(f"M(유휴 {args.idle_seconds:.0f}초) = {summary['m_idle']['private_ws']['text']} -> {v['private_ws']}"
              f" (합격선 {v['pass_mib']} MiB, 상한 {v['limit_mib']} MiB)")
    print(f"기록: {log.main_path}\n요약: {path}")
    if not guard.end():
        return EXIT_ISOLATION
    return code


if __name__ == "__main__":
    sys.exit(main())
