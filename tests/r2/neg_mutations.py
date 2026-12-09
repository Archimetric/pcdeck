"""R2-T4 반증의 음성 대조군 — 엔진·보호 코드를 **복사본에서** 일부러 망가뜨리면 기존 반증 시험이 실패하는가.

  python -I tests/r2/neg_mutations.py <scratch-dir> [clean|eng1|eng2|prot1|prot2|prot3 ...] [--out 결과.json]

저장소 파일은 건드리지 않는다. 복사본(`crates/`·`Cargo.*`·`docs/plan/03-features.md`)은 scratch 아래에 만들고(파일 삭제 없음),
별도 target 폴더(`target/r1t6-neg` 재사용 — 기본값 `CARGO_TARGET_DIR`)로 빌드한다. 같은 target 을 본체와 공유하면 cargo 가
본체 산출물을 재사용해 복사본의 변경을 못 보는 함정이 있다(R1-T6 기록).

돌리는 시험: `cargo test -p pcdeck-core --test modes_engine --test protect --no-fail-fast`
  clean  : 변경 없음 — 통과해야 한다(대조군의 대조군)
  eng1   : 동작 "실행 시작 표시"(executed_at_ms)를 안 남긴다 — 기록 후 실행(I1·I2) 위반. 경계 중단 시험이 잡아야 한다
  eng2   : 시작 시 복구가 대기 행을 마감하지 않는다 — "반쯤 적용" 상태가 남는다
  prot1  : 보호 대상의 자식·부모 번짐을 끈다(이름 뿌리 무시) — 관계 보호 위반
  prot2  : 판정 실패(알 수 없음)를 보호로 치지 않는다 — fail-closed → fail-open
  prot3  : 보호 이름 상수에서 node.exe 를 뺀다 — 문서 계약 시험이 잡아야 한다
"""
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys

REPO = pathlib.Path(__file__).resolve().parents[2]
sys.stdout.reconfigure(encoding="utf-8", errors="replace")

# (파일, 바꿀 글, 바뀐 글)
MUTATIONS = {
    "clean": None,
    "eng1": ("crates/pcdeck-core/src/modes/store.rs",
             "\"UPDATE mode_run_actions SET executed_at_ms = ?2 WHERE id = ?1 AND status = 'pending'\"",
             "\"UPDATE mode_run_actions SET executed_at_ms = NULL WHERE id = ?1 AND status = 'pending' AND ?2 > 0\""),
    "eng2": ("crates/pcdeck-core/src/modes/engine/recovery.rs",
             "store::close_pending_after_interrupt(&tx, run.id)?;", "let _ = (&tx, run.id);"),
    "prot1": ("crates/pcdeck-core/src/protect/judge.rs",
              "            return Some((Some(cat), node.exe_name.clone()));", "            let _ = cat;\n            return None;"),
    "prot2": ("crates/pcdeck-core/src/protect/judge.rs",
              "return Err(ProtectDetail::failed(&format!(\"{} 판정 실패: {why}\", reason.code())));", "let _ = why;"),
    "prot3": ("crates/pcdeck-core/src/protect/table.rs",
              "(NameCategory::Node, &[\"node.exe\"]),", "(NameCategory::Node, &[]),"),
}


def copy_tree(src, dst):
    # shutil.copy (수정 시각을 지금으로) — copy2 로 원래 시각을 보존하면 cargo 가 앞 변형이 남긴 산출물을 "최신" 으로 여겨 다시 빌드하지 않는다
    # (2026-11-09 R2-T4 첫 시도에서 clean 대조군이 직전 변형(prot3)의 바이너리로 돌아 실패한 함정).
    shutil.copytree(src, dst, ignore=shutil.ignore_patterns("target", "__pycache__", "node_modules", ".git"), copy_function=shutil.copy)


def prepare(scratch, name):
    dst = scratch / f"mut-{name}"
    if dst.exists():
        raise SystemExit(f"이미 있음: {dst}")
    dst.mkdir(parents=True)
    copy_tree(REPO / "crates", dst / "crates")
    for f in ("Cargo.toml", "Cargo.lock"):
        shutil.copy(REPO / f, dst / f)
    (dst / "docs" / "plan").mkdir(parents=True)
    shutil.copy(REPO / "docs" / "plan" / "03-features.md", dst / "docs" / "plan" / "03-features.md")
    m = MUTATIONS[name]
    if m:
        path = dst / m[0]
        s = path.read_text(encoding="utf-8")
        if s.count(m[1]) != 1:
            raise SystemExit(f"{name}: 바꿀 글이 {s.count(m[1])}번 나옴(1번이어야 함) — {m[0]}")
        path.write_text(s.replace(m[1], m[2]), encoding="utf-8")
    return dst


def run_cargo(dst):
    cargo = shutil.which("cargo") or os.path.expandvars(r"%USERPROFILE%\.cargo\bin\cargo.exe")
    env = dict(os.environ, CARGO_TARGET_DIR=str(REPO / "target" / "r1t6-neg"))
    cmd = [cargo, "test", "-p", "pcdeck-core", "--test", "modes_engine", "--test", "protect", "-j", "2", "--locked", "--no-fail-fast"]
    r = subprocess.run(cmd, cwd=str(dst), env=env, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=2400)
    out = (r.stdout or "") + (r.stderr or "")
    failed = sorted(set(re.findall(r"^test (\S+) \.\.\. FAILED", out, re.M)))
    results = re.findall(r"^test result: .*$", out, re.M)
    # 컴파일 오류만 센다("error: test failed" 는 시험 실패이지 빌드 실패가 아니다)
    errors = [ln for ln in out.splitlines() if re.match(r"error\[E\d+\]", ln) or "could not compile" in ln][:5]
    return r.returncode, failed, results, errors


def main():
    args = [a for a in sys.argv[1:]]
    out_path = None
    if "--out" in args:
        i = args.index("--out")
        out_path = args[i + 1]
        del args[i:i + 2]
    scratch = pathlib.Path(args[0])
    names = args[1:] or list(MUTATIONS)
    scratch.mkdir(parents=True, exist_ok=True)
    allres = {}
    for n in names:
        dst = prepare(scratch, n)
        rc, failed, results, errors = run_cargo(dst)
        want_fail = n != "clean"
        ok = (rc != 0 and bool(failed) and not errors) if want_fail else (rc == 0)
        allres[n] = {"mutation": MUTATIONS[n][0] if MUTATIONS[n] else None, "rc": rc, "failed_tests": failed, "test_results": results,
                     "compile_errors": errors, "pass": ok}
        print(f"== {n}: rc={rc} 실패한 시험 {len(failed)}개 -> {'대조군 통과' if ok else '대조군 실패'}")
        for f in failed:
            print("     -", f)
        if errors:
            print("     컴파일 오류:", errors)
    if out_path:
        pathlib.Path(out_path).write_text(json.dumps(allres, ensure_ascii=False, indent=1), encoding="utf-8")
    return 0 if all(v["pass"] for v in allres.values()) else 1


if __name__ == "__main__":
    sys.exit(main())
