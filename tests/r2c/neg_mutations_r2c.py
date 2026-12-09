"""R2c-T4 §8.4 "일괄 최적화 경로" 반증 - 복사본에 ① 실행 경로를 일부러 넣으면 호출 그래프 검사가 잡는가 (R2 `neg_mutations.py` 방식).

  python -I -X utf8 tests/r2c/neg_mutations_r2c.py <scratch-dir> [clean|core_trigger|core_engine|core_manual|notify|timer|queue|dash|testctl|remote ...] [--out 결과.json]

저장소 파일은 건드리지 않는다(시작·끝에 저장소 `crates/`·`ui/` 해시를 비교해 확인). 복사본(`crates/`·`ui/`·`Cargo.*`·`docs/plan/03-features.md`)은
scratch 아래에 만들고(삭제 없음) 별도 target(`target/r2c-t4-neg`)으로 빌드한다 - 복사는 수정 시각을 지금으로(R2-T4 함정).

변이 (모두 **컴파일되는** 코드 - 컴파일 오류는 검출로 세지 않는다):
  clean        : 변경 없음 - 통과해야 한다
  core_trigger : core 트리거 판정 파일(modes/trigger.rs)에 `optimize_apply_trim` 을 부르는 함수
  core_engine  : core 자동 적용 경로(modes/engine/apply.rs)에 `optimize_apply_trim` 을 부르는 메서드
  core_manual  : 수동 전용 문지기(`optimize_manual_only`)가 언제나 통과
  notify       : 앱 압박 알림 처리(notify/flow.rs)에 ① 실행 명령(OptimizeCommand::Apply)을 만드는 함수
  timer        : 앱 트리거 감시(modes_ui/triggers.rs)에 같은 함수
  queue        : 앱 작업 큐(modes_ui/worker.rs)에 같은 함수 - R2c-T3 의 고정 파일 목록 검사는 이 파일을 보지 않는다(새 전수 검사 몫)
  dash         : 대시보드 다리가 실행 명령도 받음(`dashboard_allows_optimize` = true)
  testctl      : 시험 제어 `optimize req` 가 실행 명령도 받음
  remote       : 원격 처리기 자리(`crates/pcdeck/src/remote/handler.rs`)에 일괄 최적화 해석기를 부르는 파일
돌리는 시험: core 변이 = `cargo test -p pcdeck-core --test optimize_ipc --test optimize_engine`, 앱 변이 = `cargo test -p pcdeck --bin pcdeck`,
remote = 둘 다(정적 검사는 core optimize_ipc).
"""
import hashlib
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys

REPO = pathlib.Path(__file__).resolve().parents[2]
sys.stdout.reconfigure(encoding="utf-8", errors="replace")

APPLY_FN = ("\n#[allow(dead_code)]\nfn _r2c_injected_apply() -> pcdeck_core::ipc::optimize::OptimizeCommand {\n"
            "    pcdeck_core::ipc::optimize::OptimizeCommand::Apply { step: pcdeck_core::modes::optimize::Step::Trim, preview_token: None, confirm_meeting: true }\n}\n")

# 이름: (대상 묶음, [(파일, 바꿀 글 | None=끝에 덧붙임, 바뀐 글)])
MUTATIONS = {
    "clean": ("both", []),
    "core_trigger": ("core", [("crates/pcdeck-core/src/modes/trigger.rs", None,
                               "\n#[allow(dead_code)]\nfn _r2c_injected(e: &crate::modes::Engine) {\n"
                               "    let _ = e.optimize_apply_trim(&crate::modes::Requester::user(), None, true);\n}\n")]),
    "core_engine": ("core", [("crates/pcdeck-core/src/modes/engine/apply.rs", None,
                              "\nimpl Engine {\n    #[allow(dead_code)]\n    fn _r2c_injected(&self) {\n"
                              "        let _ = self.optimize_apply_trim(&crate::modes::Requester::user(), None, true);\n    }\n}\n")]),
    "core_manual": ("core", [("crates/pcdeck-core/src/modes/engine/optimize_common.rs",
                              "if req.actor == Actor::User && req.trigger == TriggerSource::Manual && req.device_id.is_none() {",
                              "if req.actor == Actor::User || req.trigger == TriggerSource::Manual || req.device_id.is_none() || true {")]),
    "notify": ("app", [("crates/pcdeck/src/notify/flow.rs", None, APPLY_FN)]),
    "timer": ("app", [("crates/pcdeck/src/modes_ui/triggers.rs", None, APPLY_FN)]),
    "queue": ("app", [("crates/pcdeck/src/modes_ui/worker.rs", "\n#[cfg(test)]\npub fn optimize_apply_is_slow", APPLY_FN + "\n#[cfg(test)]\npub fn optimize_apply_is_slow")]),
    "dash": ("app", [("crates/pcdeck/src/dashboard/bridge.rs", "    !matches!(command, OptimizeCommand::Apply { .. })",
                      "    let _ = command;\n    true")]),
    "testctl": ("app", [("crates/pcdeck/src/app/test_control.rs", "                        | OptimizeCommand::Runs { .. }",
                         "                        | OptimizeCommand::Runs { .. }\n                        | OptimizeCommand::Apply { .. }")]),
    "remote": ("both", [("crates/pcdeck/src/remote/handler.rs", None,
                         "//! R5 원격 처리기 자리(변이)\npub fn on_message(text: &str) {\n"
                         "    let _ = pcdeck_core::ipc::optimize::OptimizeRequest::decode(text);\n}\n")]),
}


def tree_hash(root):
    h = hashlib.sha256()
    for p in sorted(root.rglob("*")):
        if p.is_file() and not any(x in p.parts for x in ("target", "__pycache__")):
            h.update(str(p.relative_to(REPO)).encode())
            h.update(p.read_bytes())
    return h.hexdigest()


def prepare(scratch, name):
    dst = scratch / f"mut-{name}"
    if dst.exists():
        raise SystemExit(f"이미 있음: {dst}")
    dst.mkdir(parents=True)
    for d in ("crates", "ui"):
        shutil.copytree(REPO / d, dst / d, ignore=shutil.ignore_patterns("target", "__pycache__", "node_modules", ".git"),
                        copy_function=shutil.copy)
    for f in ("Cargo.toml", "Cargo.lock"):
        shutil.copy(REPO / f, dst / f)
    (dst / "docs" / "plan").mkdir(parents=True)
    shutil.copy(REPO / "docs" / "plan" / "03-features.md", dst / "docs" / "plan" / "03-features.md")
    for rel, old, new in MUTATIONS[name][1]:
        path = dst / rel
        if old is None:
            path.parent.mkdir(parents=True, exist_ok=True)
            with open(path, "a", encoding="utf-8", newline="\n") as fh:
                fh.write(new)
        else:
            s = path.read_text(encoding="utf-8")
            if s.count(old) != 1:
                raise SystemExit(f"{name}: 바꿀 글이 {s.count(old)}번 나옴(1번이어야 함) - {rel}")
            path.write_text(s.replace(old, new), encoding="utf-8", newline="\n")
    return dst


def run_cargo(dst, args):
    cargo = shutil.which("cargo") or os.path.expandvars(r"%USERPROFILE%\.cargo\bin\cargo.exe")
    env = dict(os.environ, CARGO_TARGET_DIR=str(REPO / "target" / "r2c-t4-neg"))
    cmd = [cargo, "test", *args, "-j", "2", "--locked", "--no-fail-fast"]
    r = subprocess.run(cmd, cwd=str(dst), env=env, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=3600)
    out = (r.stdout or "") + (r.stderr or "")
    failed = sorted(set(re.findall(r"^test (\S+) \.\.\. FAILED", out, re.M)))
    results = re.findall(r"^test result: .*$", out, re.M)
    errors = [ln for ln in out.splitlines() if re.match(r"error\[E\d+\]", ln) or "could not compile" in ln][:5]
    return r.returncode, failed, results, errors


def main():
    args = sys.argv[1:]
    out_path = None
    if "--out" in args:
        i = args.index("--out")
        out_path = args[i + 1]
        del args[i:i + 2]
    scratch = pathlib.Path(args[0])
    names = args[1:] or list(MUTATIONS)
    scratch.mkdir(parents=True, exist_ok=True)
    before = {d: tree_hash(REPO / d) for d in ("crates", "ui")}
    allres = {}
    for n in names:
        dst = prepare(scratch, n)
        which = MUTATIONS[n][0]
        runs = []
        if which in ("core", "both"):
            runs.append(["-p", "pcdeck-core", "--test", "optimize_ipc", "--test", "optimize_engine"])
        if which in ("app", "both"):
            runs.append(["-p", "pcdeck", "--bin", "pcdeck"])
        rc_all, failed_all, results_all, errors_all = 0, [], [], []
        for a in runs:
            rc, failed, results, errors = run_cargo(dst, a)
            rc_all |= rc
            failed_all += failed
            results_all += results
            errors_all += errors
        want_fail = n != "clean"
        ok = (rc_all != 0 and bool(failed_all) and not errors_all) if want_fail else (rc_all == 0 and not failed_all)
        allres[n] = {"files": [m[0] for m in MUTATIONS[n][1]], "rc": rc_all, "failed_tests": failed_all, "test_results": results_all,
                     "compile_errors": errors_all, "pass": ok}
        print(f"== {n}: rc={rc_all} 실패한 시험 {len(failed_all)}개 -> {'대조군 통과' if ok else '대조군 실패'}", flush=True)
        for f in failed_all:
            print("     -", f, flush=True)
        if errors_all:
            print("     컴파일 오류:", errors_all, flush=True)
    after = {d: tree_hash(REPO / d) for d in ("crates", "ui")}
    allres["_repo_unchanged"] = before == after
    print("저장소 crates/·ui/ 변이 전후 해시 같음:", before == after, flush=True)
    if out_path:
        pathlib.Path(out_path).write_text(json.dumps(allres, ensure_ascii=False, indent=1), encoding="utf-8")
    return 0 if all(v["pass"] for k, v in allres.items() if not k.startswith("_")) and before == after else 1


if __name__ == "__main__":
    sys.exit(main())
