"""pcdeck R5-T2 S-7a 망 탐침 (제품 코드 아님 — 파이썬 표준 라이브러리만).

이 파일에는 주소·MAC·기기 이름을 넣지 않는다. 모두 실행 인수로 받는다.
실행: python -I -X utf8 s7probe.py <mode> [옵션]

모드
  listen  : UDP 수신(브로드캐스트·멀티캐스트·유니캐스트) + TCP 수신(에코) + 선택적 UDP 9(매직 패킷 형식 검사).
            --duration 초가 지나면 스스로 정상 종료한다(강제 종료 불필요).
  query   : PAIR_QUERY 모양 패킷을 대상별로 N회 보내고 PAIR_ANSWER 모양 응답 왕복 시간을 잰다.
  wol     : 매직 패킷(0xFF*6 + MAC*16 = 102바이트)을 UDP 9 로 N회 보낸다.
  tcprtt  : TCP 연결 + 16바이트 에코 왕복 시간(--connect-only 면 연결 시간만).
  arp     : SendARP(iphlpapi) N회 — 결과 코드·지연·기대 MAC 일치 여부(MAC 값은 기록하지 않음).
  nbr     : 이웃 표(GetIpNetEntry2) 상태 + SendARP 10회, ResolveIpNetEntry2 10회, 읽기만 10회(MAC 값 기록 안 함).

패킷 모양(PAIRING-SPEC §5.1) — 탐침만 끝에 2바이트(대상 종류 태그, 회차 번호)를 덧붙인다:
  PAIR_QUERY  = b'PCDK' 01 01 nonce(16) tag(1) seq(1) 0x00*8   (사양 v0.2 와 같은 32바이트)
  PAIR_ANSWER = b'PCDK' 01 02 nonce(16) port(2, big-endian) namelen(1) name [tag(1) seq(1)]
"""
from __future__ import annotations

import argparse
import ctypes
import json
import os
import select
import socket
import struct
import sys
import time

MAGIC = b"PCDK"
VER = 0x01
T_QUERY = 0x01
T_ANSWER = 0x02
ANSWER_NAME = b"probe"  # 실제 기기 이름을 싣지 않는다

TAGS = {"uni": 1, "bsub": 2, "blim": 3, "blimb": 4, "mc": 5}
TAG_NAMES = {v: k for k, v in TAGS.items()}


def now_ms() -> float:
    return time.time() * 1000.0


class Log:
    def __init__(self, path: str | None):
        self.fh = open(path, "a", encoding="utf-8") if path else None

    def write(self, **rec):
        rec.setdefault("t_ms", round(now_ms(), 3))
        line = json.dumps(rec, ensure_ascii=False)
        if self.fh:
            self.fh.write(line + "\n")
            self.fh.flush()
        print(line, flush=True)

    def close(self):
        if self.fh:
            self.fh.close()


def parse_mac(text: str) -> bytes:
    hexs = text.replace("-", "").replace(":", "").strip()
    raw = bytes.fromhex(hexs)
    if len(raw) != 6:
        raise ValueError("MAC 은 6바이트")
    return raw


def parse_targets(items: list[str]) -> list[tuple[str, str, str | None]]:
    """label=addr[@bindip] 목록."""
    out = []
    for it in items:
        label, _, rest = it.partition("=")
        addr, _, bind = rest.partition("@")
        if label not in TAGS and label not in ("tcp", "ssh", "ts", "lan"):
            # tcprtt·wol 는 자유 라벨 허용
            pass
        out.append((label, addr, bind or None))
    return out


# ---------------------------------------------------------------- listen
def cmd_listen(a) -> int:
    log = Log(a.log)
    deadline = time.monotonic() + a.duration
    socks = {}
    self_mac = parse_mac(a.self_mac) if a.self_mac else None
    self_ips = set(filter(None, (a.self_ips or "").split(",")))

    def try_bind(name, factory):
        try:
            s = factory()
            socks[name] = s
            log.write(ev="bind", sock=name, ok=True)
        except OSError as e:
            log.write(ev="bind", sock=name, ok=False, err=f"{type(e).__name__}:{e.errno}:{e.strerror}")

    def mk_udp():
        s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        s.bind((a.bind, a.port))
        if a.mcast_group:
            mreq = socket.inet_aton(a.mcast_group) + socket.inet_aton(a.mcast_iface or "0.0.0.0")
            s.setsockopt(socket.IPPROTO_IP, socket.IP_ADD_MEMBERSHIP, mreq)
        s.setblocking(False)
        return s

    def mk_tcp():
        s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        s.bind((a.bind, a.tcp_port or a.port))
        s.listen(8)
        s.setblocking(False)
        return s

    def mk_wol():
        s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        s.bind((a.bind, 9))
        s.setblocking(False)
        return s

    try_bind("udp", mk_udp)
    try_bind("tcp", mk_tcp)
    if a.wol:
        try_bind("wol", mk_wol)
    log.write(ev="listen_start", duration_s=a.duration, port=a.port, bind=a.bind, mcast=bool(a.mcast_group), wol=bool(a.wol))

    counts: dict[str, int] = {}
    last_answer: dict[str, float] = {}
    while True:
        left = deadline - time.monotonic()
        if left <= 0:
            break
        rlist = list(socks.values())
        if not rlist:
            time.sleep(min(left, 0.5))
            continue
        try:
            ready, _, _ = select.select(rlist, [], [], min(left, 0.5))
        except OSError as e:
            log.write(ev="select_err", err=str(e))
            time.sleep(0.2)
            continue
        for s in ready:
            name = next(k for k, v in socks.items() if v is s)
            if name == "udp":
                try:
                    data, src = s.recvfrom(2048)
                except (ConnectionResetError, BlockingIOError):
                    continue
                own = src[0] in self_ips
                if len(data) >= 22 and data[:4] == MAGIC and data[4] == VER and data[5] == T_QUERY:
                    nonce = data[6:22]
                    tag = TAG_NAMES.get(data[22], "?") if len(data) > 22 else "?"
                    seq = data[23] if len(data) > 23 else -1
                    key = f"query:{tag}:{'self' if own else 'peer'}"
                    counts[key] = counts.get(key, 0) + 1
                    log.write(ev="rx_query", tag=tag, seq=seq, src=src[0], own=own, n=len(data))
                    if a.answer and not own:
                        # 같은 발신자에 초당 1회(사양서 §5.1) — 시험 간격은 0.5초 이상이므로 0.4초로 완화해 기록
                        if now_ms() - last_answer.get(src[0], 0) >= 400:
                            last_answer[src[0]] = now_ms()
                            ans = (MAGIC + bytes([VER, T_ANSWER]) + nonce + struct.pack(">H", a.port)
                                   + bytes([len(ANSWER_NAME)]) + ANSWER_NAME + data[22:24])
                            try:
                                s.sendto(ans, src)
                                log.write(ev="tx_answer", tag=tag, seq=seq, dst=src[0])
                            except OSError as e:
                                log.write(ev="tx_answer_err", err=str(e))
                else:
                    log.write(ev="rx_udp_other", src=src[0], n=len(data))
            elif name == "tcp":
                try:
                    c, src = s.accept()
                except BlockingIOError:
                    continue
                c.settimeout(2.0)
                try:
                    data = c.recv(64)
                    if data:
                        c.sendall(data)
                    log.write(ev="rx_tcp", src=src[0], n=len(data))
                    counts["tcp"] = counts.get("tcp", 0) + 1
                except OSError as e:
                    log.write(ev="rx_tcp_err", src=src[0], err=str(e))
                finally:
                    c.close()
            elif name == "wol":
                try:
                    data, src = s.recvfrom(2048)
                except (ConnectionResetError, BlockingIOError):
                    continue
                ok = len(data) == 102 and data[:6] == b"\xff" * 6
                mac = data[6:12] if ok else b""
                ok = ok and all(data[6 + 6 * i: 12 + 6 * i] == mac for i in range(16))
                match = bool(ok and self_mac is not None and mac == self_mac)
                counts["wol"] = counts.get("wol", 0) + 1
                log.write(ev="rx_wol", src=src[0], n=len(data), format_ok=ok, mac_is_self=match,
                          own=src[0] in self_ips)
    for s in socks.values():
        s.close()
    log.write(ev="listen_end", counts=counts)
    log.close()
    return 0


# ---------------------------------------------------------------- query
def cmd_query(a) -> int:
    log = Log(a.log)
    for label, addr, bind in parse_targets(a.targets):
        ok_n = 0
        rtts = []
        for i in range(a.count):
            s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
            try:
                if label in ("bsub", "blim", "blimb"):
                    s.setsockopt(socket.SOL_SOCKET, socket.SO_BROADCAST, 1)
                if label == "mc":
                    s.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_TTL, 1)
                    s.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_LOOP, 0)
                    if bind:
                        s.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_IF, socket.inet_aton(bind))
                if bind and label != "mc":
                    s.bind((bind, 0))
                nonce = os.urandom(16)
                # 사양 v0.2 §5.1 과 같은 32바이트 길이. 탐침만 채움 앞 2바이트에 (태그, 회차)를 싣는다.
                pkt = (MAGIC + bytes([VER, T_QUERY]) + nonce + bytes([TAGS.get(label, 0), i & 0xFF])
                       + b"\x00" * 8)
                assert len(pkt) == 32
                t0 = time.perf_counter()
                s.sendto(pkt, (addr, a.port))
                got = None
                src = None
                s.settimeout(a.timeout)
                end = t0 + a.timeout
                while time.perf_counter() < end:
                    s.settimeout(max(0.01, end - time.perf_counter()))
                    try:
                        data, src = s.recvfrom(2048)
                    except socket.timeout:
                        break
                    except ConnectionResetError:
                        continue
                    if len(data) >= 22 and data[:4] == MAGIC and data[5] == T_ANSWER and data[6:22] == nonce:
                        got = (time.perf_counter() - t0) * 1000.0
                        break
                if got is not None:
                    ok_n += 1
                    rtts.append(got)
                log.write(ev="query", label=label, seq=i, answered=got is not None,
                          rtt_ms=None if got is None else round(got, 3),
                          answer_src=src[0] if (got is not None and src) else None)
            except OSError as e:
                log.write(ev="query_err", label=label, seq=i, err=f"{type(e).__name__}:{e.errno}:{e.strerror}")
            finally:
                s.close()
            time.sleep(a.interval)
        log.write(ev="query_summary", label=label, answered=ok_n, count=a.count, rtt_ms=summarize(rtts))
    log.close()
    return 0


# ---------------------------------------------------------------- wol
def cmd_wol(a) -> int:
    log = Log(a.log)
    mac = parse_mac(a.mac)
    pkt = b"\xff" * 6 + mac * 16
    assert len(pkt) == 102
    for label, addr, bind in parse_targets(a.targets):
        sent = 0
        for i in range(a.count):
            s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
            try:
                s.setsockopt(socket.SOL_SOCKET, socket.SO_BROADCAST, 1)
                if bind:
                    s.bind((bind, 0))
                n = s.sendto(pkt, (addr, 9))
                sent += 1 if n == 102 else 0
                log.write(ev="wol_tx", label=label, seq=i, bytes=n)
            except OSError as e:
                log.write(ev="wol_tx_err", label=label, seq=i, err=f"{type(e).__name__}:{e.errno}:{e.strerror}")
            finally:
                s.close()
            time.sleep(a.interval)
        log.write(ev="wol_summary", label=label, sent=sent, count=a.count)
    log.close()
    return 0


# ---------------------------------------------------------------- tcprtt
def cmd_tcprtt(a) -> int:
    log = Log(a.log)
    for label, hostport, _ in parse_targets(a.targets):
        host, _, port = hostport.rpartition(":")
        port = int(port)
        conn_ms, rtt_ms, ok_n = [], [], 0
        for i in range(a.count):
            s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
            s.settimeout(a.timeout)
            rec = {"ev": "tcp", "label": label, "seq": i}
            try:
                t0 = time.perf_counter()
                s.connect((host, port))
                t1 = time.perf_counter()
                rec["connect_ms"] = round((t1 - t0) * 1000.0, 3)
                conn_ms.append(rec["connect_ms"])
                if a.connect_only:
                    ok_n += 1
                    rec["ok"] = True
                else:
                    nonce = os.urandom(16)
                    t2 = time.perf_counter()
                    s.sendall(nonce)
                    buf = b""
                    while len(buf) < 16:
                        chunk = s.recv(16 - len(buf))
                        if not chunk:
                            break
                        buf += chunk
                    t3 = time.perf_counter()
                    rec["ok"] = buf == nonce
                    if rec["ok"]:
                        ok_n += 1
                        rec["echo_ms"] = round((t3 - t2) * 1000.0, 3)
                        rtt_ms.append(rec["echo_ms"])
            except OSError as e:
                rec["ok"] = False
                rec["err"] = f"{type(e).__name__}:{getattr(e, 'errno', None)}"
            finally:
                s.close()
            log.write(**rec)
            time.sleep(a.interval)
        log.write(ev="tcp_summary", label=label, ok=ok_n, count=a.count,
                  connect_ms=summarize(conn_ms), echo_ms=summarize(rtt_ms))
    log.close()
    return 0


# ---------------------------------------------------------------- arp
def cmd_arp(a) -> int:
    log = Log(a.log)
    iphlp = ctypes.WinDLL("iphlpapi")
    send_arp = iphlp.SendARP
    send_arp.argtypes = [ctypes.c_uint32, ctypes.c_uint32, ctypes.c_void_p, ctypes.POINTER(ctypes.c_ulong)]
    send_arp.restype = ctypes.c_ulong
    dest = struct.unpack("<I", socket.inet_aton(a.ip))[0]  # IPAddr = 네트워크 바이트 순서 그대로의 DWORD
    expect = parse_mac(a.expect_mac) if a.expect_mac else None
    lat, ok_n = [], 0
    for i in range(a.count):
        buf = (ctypes.c_ubyte * 8)()
        ln = ctypes.c_ulong(6)
        t0 = time.perf_counter()
        rc = send_arp(dest, 0, ctypes.byref(buf), ctypes.byref(ln))
        ms = (time.perf_counter() - t0) * 1000.0
        mac = bytes(buf[: ln.value])
        match = expect is not None and rc == 0 and mac == expect
        ok_n += 1 if rc == 0 else 0
        lat.append(ms)
        log.write(ev="arp", seq=i, rc=rc, len=ln.value, ms=round(ms, 3), mac_matches_expected=match)
        time.sleep(a.interval)
    log.write(ev="arp_summary", ok=ok_n, count=a.count, ms=summarize(lat))
    log.close()
    return 0


# ---------------------------------------------------------------- nbr (이웃 표 + SendARP + ResolveIpNetEntry2)
NLNS = {0: "Unreachable", 1: "Incomplete", 2: "Probe", 3: "Delay", 4: "Stale", 5: "Reachable", 6: "Permanent"}


class SOCKADDR_INET(ctypes.Structure):
    # union { SOCKADDR_IN; SOCKADDR_IN6; ADDRESS_FAMILY } — 28바이트. IPv4 만 쓰므로 바이트 배열로 채운다.
    _fields_ = [("raw", ctypes.c_ubyte * 28)]


class MIB_IPNET_ROW2(ctypes.Structure):
    _fields_ = [
        ("Address", SOCKADDR_INET),
        ("InterfaceIndex", ctypes.c_ulong),
        ("InterfaceLuid", ctypes.c_uint64),
        ("PhysicalAddress", ctypes.c_ubyte * 32),
        ("PhysicalAddressLength", ctypes.c_ulong),
        ("State", ctypes.c_int),
        ("Flags", ctypes.c_ubyte),
        ("ReachabilityTime", ctypes.c_ulong),
    ]


def _row_for(ip: str, if_index: int) -> MIB_IPNET_ROW2:
    row = MIB_IPNET_ROW2()
    raw = bytes([2, 0, 0, 0]) + socket.inet_aton(ip)  # si_family=AF_INET, sin_port=0, sin_addr
    for k, b in enumerate(raw):
        row.Address.raw[k] = b
    row.InterfaceIndex = if_index
    return row


def cmd_nbr(a) -> int:
    log = Log(a.log)
    assert ctypes.sizeof(MIB_IPNET_ROW2) == 88, ctypes.sizeof(MIB_IPNET_ROW2)
    iphlp = ctypes.WinDLL("iphlpapi")
    get_entry = iphlp.GetIpNetEntry2
    get_entry.argtypes = [ctypes.POINTER(MIB_IPNET_ROW2)]
    get_entry.restype = ctypes.c_ulong
    resolve = iphlp.ResolveIpNetEntry2
    resolve.argtypes = [ctypes.POINTER(MIB_IPNET_ROW2), ctypes.c_void_p]
    resolve.restype = ctypes.c_ulong
    send_arp = iphlp.SendARP
    send_arp.argtypes = [ctypes.c_uint32, ctypes.c_uint32, ctypes.c_void_p, ctypes.POINTER(ctypes.c_ulong)]
    send_arp.restype = ctypes.c_ulong
    expect = parse_mac(a.expect_mac) if a.expect_mac else None
    dest = struct.unpack("<I", socket.inet_aton(a.ip))[0]

    def state_now():
        row = _row_for(a.ip, a.if_index)
        t0 = time.perf_counter()
        rc = get_entry(ctypes.byref(row))
        ms = (time.perf_counter() - t0) * 1000.0
        st = NLNS.get(row.State, str(row.State)) if rc == 0 else None
        mac = bytes(row.PhysicalAddress[: row.PhysicalAddressLength]) if rc == 0 else b""
        return rc, st, ms, (expect is not None and mac == expect)

    # A) GetIpNetEntry2 상태 → SendARP → 상태 (캐시 생략 여부를 지연으로 본다)
    lat, ok_n = [], 0
    for i in range(a.count):
        rc0, st0, _, _ = state_now()
        buf = (ctypes.c_ubyte * 8)()
        ln = ctypes.c_ulong(6)
        t0 = time.perf_counter()
        rc = send_arp(dest, 0, ctypes.byref(buf), ctypes.byref(ln))
        ms = (time.perf_counter() - t0) * 1000.0
        mac = bytes(buf[: ln.value])
        rc1, st1, _, _ = state_now()
        ok_n += 1 if rc == 0 else 0
        lat.append(ms)
        log.write(ev="sendarp", seq=i, state_before=st0, rc=rc, ms=round(ms, 3),
                  mac_matches_expected=(expect is not None and rc == 0 and mac == expect), state_after=st1)
        time.sleep(a.interval)
    log.write(ev="sendarp_summary", ok=ok_n, count=a.count, ms=summarize(lat))

    # B) ResolveIpNetEntry2 (문서: 기존 항목을 비우고 ARP 요청을 보내 해석)
    lat, ok_n, codes = [], 0, {}
    for i in range(a.count):
        row = _row_for(a.ip, a.if_index)
        t0 = time.perf_counter()
        rc = resolve(ctypes.byref(row), None)
        ms = (time.perf_counter() - t0) * 1000.0
        mac = bytes(row.PhysicalAddress[: row.PhysicalAddressLength]) if rc == 0 else b""
        codes[str(rc)] = codes.get(str(rc), 0) + 1
        ok_n += 1 if rc == 0 else 0
        lat.append(ms)
        log.write(ev="resolve", seq=i, rc=rc, ms=round(ms, 3),
                  state=NLNS.get(row.State, str(row.State)) if rc == 0 else None,
                  mac_matches_expected=(expect is not None and mac == expect))
        time.sleep(a.interval)
    log.write(ev="resolve_summary", ok=ok_n, count=a.count, codes=codes, ms=summarize(lat))

    # C) GetIpNetEntry2 읽기만 10회
    lat, states = [], {}
    for i in range(a.count):
        rc, st, ms, match = state_now()
        states[str(st)] = states.get(str(st), 0) + 1
        lat.append(ms)
        log.write(ev="getentry", seq=i, rc=rc, state=st, ms=round(ms, 3), mac_matches_expected=match)
        time.sleep(a.interval)
    log.write(ev="getentry_summary", states=states, count=a.count, ms=summarize(lat))
    log.close()
    return 0


def summarize(xs: list[float]) -> dict | None:
    if not xs:
        return None
    ys = sorted(xs)
    def pct(p):
        k = max(0, min(len(ys) - 1, int(round(p / 100.0 * (len(ys) - 1)))))
        return round(ys[k], 3)
    return {"n": len(ys), "min": round(ys[0], 3), "p50": pct(50), "p95": pct(95), "max": round(ys[-1], 3)}


def main(argv: list[str]) -> int:
    p = argparse.ArgumentParser(description="pcdeck S-7a 탐침")
    sub = p.add_subparsers(dest="mode", required=True)

    l = sub.add_parser("listen")
    l.add_argument("--port", type=int, required=True)
    l.add_argument("--tcp-port", type=int)
    l.add_argument("--duration", type=float, required=True)
    l.add_argument("--mcast-group")
    l.add_argument("--mcast-iface")
    l.add_argument("--wol", action="store_true")
    l.add_argument("--self-mac")
    l.add_argument("--self-ips")
    l.add_argument("--answer", action="store_true")
    l.add_argument("--bind", default="0.0.0.0", help="수신 주소(기본 전체). Tailscale 경로만 따로 잴 때 그 주소")
    l.add_argument("--log")

    q = sub.add_parser("query")
    q.add_argument("--port", type=int, required=True)
    q.add_argument("--targets", nargs="+", required=True)
    q.add_argument("--count", type=int, default=10)
    q.add_argument("--interval", type=float, default=0.6)
    q.add_argument("--timeout", type=float, default=1.0)
    q.add_argument("--log")

    w = sub.add_parser("wol")
    w.add_argument("--mac", required=True)
    w.add_argument("--targets", nargs="+", required=True)
    w.add_argument("--count", type=int, default=10)
    w.add_argument("--interval", type=float, default=0.6)
    w.add_argument("--log")

    t = sub.add_parser("tcprtt")
    t.add_argument("--targets", nargs="+", required=True)
    t.add_argument("--count", type=int, default=10)
    t.add_argument("--interval", type=float, default=0.3)
    t.add_argument("--timeout", type=float, default=3.0)
    t.add_argument("--connect-only", action="store_true")
    t.add_argument("--log")

    r = sub.add_parser("arp")
    r.add_argument("--ip", required=True)
    r.add_argument("--count", type=int, default=10)
    r.add_argument("--interval", type=float, default=0.5)
    r.add_argument("--expect-mac")
    r.add_argument("--log")

    n = sub.add_parser("nbr")
    n.add_argument("--ip", required=True)
    n.add_argument("--if-index", type=int, required=True)
    n.add_argument("--count", type=int, default=10)
    n.add_argument("--interval", type=float, default=0.5)
    n.add_argument("--expect-mac")
    n.add_argument("--log")

    a = p.parse_args(argv)
    return {"listen": cmd_listen, "query": cmd_query, "wol": cmd_wol, "tcprtt": cmd_tcprtt, "arp": cmd_arp,
            "nbr": cmd_nbr}[a.mode](a)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
