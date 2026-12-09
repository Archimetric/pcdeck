"""R5-T8 정적 검사 — 금지 호출 `peers` 규칙(G-6·AC-37 첫 절)·`peers*.js` 마크업 API·Noise 벡터 라이선스·결과물 반입 여부 + 음성 대조군.

  python -I -X utf8 tests/r5/t8_static.py [--exe <release pcdeck.exe>]

R5-T8b: ①② 의 `peers` 규칙(화면 캡처·입력 주입·프로세스 생성)과 하드웨어 식별 조회 규칙은 `tools/check_forbidden_calls.py` 로 옮겼다
(T8 발견 5, CTO 결정 — 대조군은 `tools/test_check_tools.py` PeersRules). 이 파일은 그 규칙·경로·허용 목록을 도구에서 읽어 쓴다(한 벌).

① G-6 `peers` 금지 호출: 내 기기 소스(코어 `peers/**`·`ipc/peers.rs`, 앱 `dashboard/peers_job.rs`·`notify/peers*.rs`·
   `app/startup/peer_*.rs`·`peers_loopback.rs`)에 화면 캡처(`BitBlt`·`PrintWindow`·`StretchBlt`·Desktop Duplication·`Graphics.Capture`)·
   입력 주입(`SendInput`·`keybd_event`·`mouse_event`·`SendKeys`·`PostMessage`+키 메시지)·프로세스 생성(`CreateProcess*`·`ShellExecute*`·
   `WinExec`·`std::process::Command`) 0. 주석 줄도 본다(이름 자체를 쓰지 않는다 — 기존 검사기 방침과 같음).
② AC-37 하드웨어 식별 조회: 제품 소스 전체(`crates/*/src`)에 SMBIOS·볼륨 일련번호·WMI 하드웨어 클래스·`MachineGuid`·CPUID·디스크
   일련번호·하드웨어 프로필 조회 0. 그리고 `device_id` 계산(`store.rs`·`keys.rs`)이 어댑터·MAC·컴퓨터 이름을 읽지 않는다(MAC 은 깨우기용으로만
   `net/adapters.rs` 에서 읽는다 — §10.2).
③ §21 `peers*.js` 마크업 API 0 — `dash_peers.py` 와 같은 목록을 독립 구현(두 검사가 같은 결론인지).
④ Noise 벡터 파일: README 표의 SHA-256 = 실제 파일, README 에 Unlicense 원문·MIT 고지 있음, 결과물(release exe)에 벡터 바이트 0(시험 전용).
⑤ 음성 대조군: ①②③④ 각각 일부러 넣은 결함 1건씩 → 검출(RG3 · R-17).
"""
import argparse
import hashlib
import pathlib
import re
import sys

REPO = pathlib.Path(__file__).resolve().parents[2]
CORE = REPO / "crates" / "pcdeck-core" / "src"
APP = REPO / "crates" / "pcdeck" / "src"
UI = REPO / "ui" / "dashboard"
NOISE = REPO / "crates" / "pcdeck-core" / "tests" / "fixtures" / "noise"

# ①② 의 규칙은 R5-T8b 에 `tools/check_forbidden_calls.py` 로 옮겼다(T8 발견 5 — 대조군은 tools/test_check_tools.py PeersRules).
# 이 파일은 같은 규칙을 **도구에서 읽어** 쓴다 — 두 벌을 두지 않는다.
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2] / "tools"))
import check_forbidden_calls as CFC  # noqa: E402

PEERS_FORBIDDEN = {name: rx.pattern for name, rx, _ in CFC.PEERS_PATTERNS}
HARDWARE_ID = CFC.HARDWARE_ID.pattern
# device_id 계산 경로에 들어가면 안 되는 이름(MAC·어댑터·컴퓨터 이름)
ID_PATH_BANNED = r"physical_macs|GetAdaptersAddresses|adapters::|COMPUTERNAME|GetComputerName|mac_addresses"
MARKUP_APIS = ["innerHTML", "outerHTML", "insertAdjacentHTML", "document.write", "setAttribute('href'", "setAttribute('src'",
               "setAttribute('style'", "setAttribute('on", "DOMParser", "createContextualFragment", ".html("]


class Checks:
    def __init__(self):
        self.results = []

    def check(self, name, ok, detail=""):
        self.results.append((name, bool(ok)))
        print(("PASS " if ok else "FAIL ") + name + ((" :: " + str(detail)[:400]) if detail and not ok else ""), flush=True)
        return bool(ok)


def read(p):
    return pathlib.Path(p).read_text(encoding="utf-8")


def peers_files():
    """내 기기 소스 — 도구의 경로 규칙(`is_peers_source`) 그대로."""
    return sorted(p for p in REPO.glob("crates/*/src/**/*.rs") if CFC.is_peers_source(p.relative_to(REPO).as_posix()))


# 하드웨어 조회 이름이 있어도 되는 파일(사유) — 도구의 허용 목록 그대로. 내 기기 소스가 이 파일을 부르면 실패(아래 ②).
HW_ALLOWED = CFC.HARDWARE_ALLOWED


def rel(p):
    return pathlib.Path(p).relative_to(REPO).as_posix()


def forbidden_hits(text, pattern):
    return [(i + 1, ln.strip()[:120]) for i, ln in enumerate(text.splitlines()) if re.search(pattern, ln)]


def fn_body(src, name):
    m = re.search(r"\bfn\s+" + re.escape(name) + r"\b[^{]*\{", src)
    if not m:
        return None
    depth, i = 1, m.end()
    while i < len(src) and depth:
        depth += (src[i] == "{") - (src[i] == "}")
        i += 1
    return src[m.start():i]


def id_path_bodies(store_src, keys_src):
    """`device_id` 를 계산·정하는 함수 본문들."""
    out = {}
    for src, label in ((store_src, "store.rs"), (keys_src, "keys.rs")):
        for m in re.finditer(r"\bfn\s+(\w*(?:device_id|create_first|replace_unreadable|adopt_orphan)\w*)\s*[(<]", src):
            body = fn_body(src, m.group(1))
            if body:
                out["%s::%s" % (label, m.group(1))] = body
    return out


def markup_hits(js):
    code = re.sub(r"(?m)^\s*//.*$|\s//\s.*$", "", re.sub(r"/\*.*?\*/", "", js, flags=re.S))
    return [b for b in MARKUP_APIS if b in code]


def readme_hashes(readme):
    """README 표에서 (파일, 이 파일 SHA-256)."""
    out = {}
    for ln in readme.splitlines():
        m = re.match(r"\|\s*`([\w.]+\.json)`\s*\|", ln)
        if m:
            hs = re.findall(r"`([0-9a-f]{64})`", ln)
            if len(hs) >= 2:
                out[m.group(1)] = hs[1]
    return out


def noise_checks(C, readme, files, exe_bytes, label=""):
    table = readme_hashes(readme)
    C.check("④%s README 표에 두 벡터 파일" % label, set(table) == {"cacophony_xx_ik.json", "snow_xx_ik.json"}, table)
    for name, want in table.items():
        got = hashlib.sha256(files.get(name, b"")).hexdigest()
        C.check("④%s %s SHA-256 = README 표" % (label, name), got == want, (got[:16], want[:16]))
    C.check("④%s README 에 Unlicense 원문 · MIT 허가 고지" % label,
            "This is free and unencumbered software released into the public domain." in readme and
            "Permission is hereby granted, free of charge" in readme)
    if exe_bytes is not None:
        probes = []
        for name, body in files.items():
            probes += re.findall(rb'"([0-9a-f]{64,})"', body)[:6]
        leaked = [p[:16] for p in probes if p in exe_bytes or bytes.fromhex(p.decode())[:32] in exe_bytes]
        C.check("④%s release 결과물에 벡터 바이트 0(16진·원시, 표본 %d)" % (label, len(probes)), probes and not leaked, leaked)


def run(C, exe):
    # ① G-6
    files = peers_files()
    C.check("① 검사 대상 내 기기 소스 %d개(코어·앱)" % len(files), len(files) >= 25, [rel(f) for f in files][:5])
    for kind, pat in PEERS_FORBIDDEN.items():
        hits = {rel(f): forbidden_hits(read(f), pat) for f in files}
        hits = {k: v for k, v in hits.items() if v}
        C.check("① G-6 %s 호출 0 (내 기기 소스)" % kind, not hits, hits)
    # ② AC-37
    prod = [p for p in sorted(REPO.glob("crates/*/src/**/*.rs"))]
    hw = {rel(p): forbidden_hits(read(p), HARDWARE_ID) for p in prod}
    hw = {k: v for k, v in hw.items() if v}
    in_peers = {k: v for k, v in hw.items() if k in {rel(f) for f in files}}
    C.check("② AC-37 하드웨어 식별 조회 호출 0 — 내 기기 소스", not in_peers, in_peers)
    outside = sorted(set(hw) - set(HW_ALLOWED))
    C.check("② AC-37 제품 소스 %d개 중 하드웨어 조회 이름은 허용 목록 파일에만(%s)" % (len(prod), ", ".join(HW_ALLOWED)), not outside,
            {k: hw[k] for k in outside})
    reach = {rel(f): re.findall(r"fsops::volume|volume::|storage::fsops", read(f)) for f in files}
    reach = {k: v for k, v in reach.items() if v}
    C.check("② 내 기기 소스는 허용 목록 파일(저장공간 볼륨 판별)을 부르지 않는다", not reach, reach)
    store_src, keys_src = read(CORE / "peers" / "store.rs"), read(CORE / "peers" / "keys.rs")
    bodies = id_path_bodies(store_src, keys_src)
    C.check("② device_id 계산 함수를 찾음(%d개)" % len(bodies), len(bodies) >= 3, list(bodies))
    bad = {k: re.findall(ID_PATH_BANNED, v) for k, v in bodies.items() if re.search(ID_PATH_BANNED, v)}
    C.check("② device_id 계산 경로에 MAC·어댑터·컴퓨터 이름 0", not bad, bad)
    mac_readers = [rel(p) for p in prod if any("GetAdaptersAddresses" in ln and not ln.lstrip().startswith("//")
                                                 for ln in read(p).splitlines())]
    C.check("② 어댑터(MAC) 조회 호출은 peers/net/adapters.rs 한 곳(주석 줄 제외)",
            mac_readers == ["crates/pcdeck-core/src/peers/net/adapters.rs"], mac_readers)
    # ③ §21
    js = {f.name: read(f) for f in sorted(UI.glob("peers*.js"))}
    C.check("③ peers*.js %d개" % len(js), len(js) >= 6, list(js))
    hits = {k: markup_hits(v) for k, v in js.items() if markup_hits(v)}
    C.check("③ §21 peers*.js 마크업 API 0", not hits, hits)
    # ④ Noise
    readme = read(NOISE / "README.md")
    vec = {p.name: p.read_bytes() for p in NOISE.glob("*.json")}
    exe_bytes = pathlib.Path(exe).read_bytes() if exe and pathlib.Path(exe).exists() else None
    if exe_bytes is None:
        C.check("④ release 결과물이 있다(%s)" % exe, False, "cargo build --release -j 2 -p pcdeck 뒤에 돌린다")
    noise_checks(C, readme, vec, exe_bytes)
    return files, store_src, keys_src, js, readme, vec, exe_bytes


def negative(C, files, store_src, keys_src, js, readme, vec, exe_bytes):
    """⑤ 음성 대조군 — 결함 1건을 넣은 사본(메모리 안 문자열)에서 검사가 걸려야 한다."""
    sample = read(files[0])
    injections = {
        "화면 캡처": "\nfn x() { unsafe { BitBlt(dc, 0, 0, w, h, src, 0, 0, SRCCOPY) }; }\n",
        "입력 주입": "\nfn x() { unsafe { SendInput(&inputs, size) }; }\n",
        "프로세스 생성": "\nfn x() { let _ = std::process::Command::new(\"cmd\").spawn(); }\n",
    }
    for kind, inj in injections.items():
        C.check("⑤ 대조군 G-6 %s 1건을 넣은 사본은 걸린다" % kind, bool(forbidden_hits(sample + inj, PEERS_FORBIDDEN[kind])))
    C.check("⑤ 대조군 G-6 깨끗한 사본은 통과", not any(forbidden_hits(sample, p) for p in PEERS_FORBIDDEN.values()))
    C.check("⑤ 대조군 AC-37 GetVolumeInformationW 를 넣은 사본은 걸린다",
            bool(forbidden_hits("fn id() { GetVolumeInformationW(root, None, Some(&mut serial), None, None, None); }", HARDWARE_ID)))
    C.check("⑤ 대조군 AC-37 WMI Win32_BaseBoard 질의를 넣은 사본은 걸린다", bool(forbidden_hits('q("SELECT SerialNumber FROM Win32_BaseBoard")', HARDWARE_ID)))
    # device_id 계산에 MAC 을 섞은 사본
    m = re.search(r"\bfn\s+(\w*device_id\w*)\s*[(<]", store_src)
    if m:
        body = fn_body(store_src, m.group(1))
        broken = store_src.replace(body, body[:-1] + "    let _m = env.physical_macs();\n}", 1)
        bad = {k: v for k, v in id_path_bodies(broken, keys_src).items() if re.search(ID_PATH_BANNED, v)}
        C.check("⑤ 대조군 device_id 계산에 physical_macs 를 섞은 사본은 걸린다", bool(bad))
    else:
        C.check("⑤ 대조군 device_id 함수 찾기", False, "store.rs 에 device_id 함수 없음")
    name, body = next(iter(js.items()))
    C.check("⑤ 대조군 §21 이름을 innerHTML 로 넣는 사본은 걸린다(%s)" % name, "innerHTML" in markup_hits(body + "\nel.innerHTML = d.name;\n"))
    sink = Checks()
    sink.check = lambda n, ok, d="": (sink.results.append((n, bool(ok))), bool(ok))[1]
    tampered = dict(vec)
    k0 = sorted(tampered)[0]
    tampered[k0] = tampered[k0].replace(b'"', b"'", 1)
    noise_checks(sink, readme, tampered, None, "(대조)")
    C.check("⑤ 대조군 벡터 파일 1바이트 바꾼 사본은 해시 대조에서 걸린다", any(ok is False for _, ok in sink.results))
    sink2 = Checks()
    sink2.check = lambda n, ok, d="": (sink2.results.append((n, bool(ok))), bool(ok))[1]
    fake_exe = (exe_bytes or b"MZ") + b"\x00" + re.findall(rb'"([0-9a-f]{64,})"', vec[k0])[0]
    noise_checks(sink2, readme, vec, fake_exe, "(대조)")
    C.check("⑤ 대조군 벡터 16진을 심은 가짜 결과물은 걸린다", any(ok is False for _, ok in sink2.results))
    sink3 = Checks()
    sink3.check = lambda n, ok, d="": (sink3.results.append((n, bool(ok))), bool(ok))[1]
    noise_checks(sink3, readme.replace("This is free and unencumbered", "This is"), vec, None, "(대조)")
    C.check("⑤ 대조군 README 에서 Unlicense 원문을 지운 사본은 걸린다", any(ok is False for _, ok in sink3.results))


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(REPO / "target" / "release" / "pcdeck.exe"))
    a = ap.parse_args()
    C = Checks()
    got = run(C, a.exe)
    negative(C, *got)
    p = sum(1 for _, ok in C.results if ok)
    f = sum(1 for _, ok in C.results if not ok)
    print("RESULT pass=%d fail=%d" % (p, f), flush=True)
    return 1 if f else 0


if __name__ == "__main__":
    sys.exit(main())
