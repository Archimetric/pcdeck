"""pcdeck R5-T2 O-#27 ⑧: UDP 소켓의 SIO_UDP_CONNRESET 기본 동작 (루프백만, 방화벽 무관).

닫힌 루프백 포트로 UDP 를 보낸 뒤 같은 소켓에서 recvfrom 하면, 기본값(켜짐)일 때
ICMP 포트 도달 불가가 WSAECONNRESET(10054)으로 올라온다. 끈 소켓과 비교한다.
실행: python -I -X utf8 s7connreset.py
"""
import ctypes
import json
import socket
import sys

SIO_UDP_CONNRESET = 0x9800000C  # _WSAIOW(IOC_VENDOR, 12)


def closed_port() -> int:
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.bind(("127.0.0.1", 0))
    port = s.getsockname()[1]
    s.close()  # 이제 아무도 안 듣는 포트
    return port


def trial(disable: bool) -> dict:
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.bind(("127.0.0.1", 0))
    if disable:
        # Python socket.ioctl 은 이 코드를 받지 않는다 → WSAIoctl 직접 호출(BOOL FALSE = 끔)
        ws2 = ctypes.WinDLL("ws2_32")
        ws2.WSAIoctl.argtypes = [ctypes.c_size_t, ctypes.c_ulong, ctypes.c_void_p, ctypes.c_ulong,
                                 ctypes.c_void_p, ctypes.c_ulong, ctypes.POINTER(ctypes.c_ulong),
                                 ctypes.c_void_p, ctypes.c_void_p]
        ws2.WSAIoctl.restype = ctypes.c_int
        flag = ctypes.c_int(0)
        ret = ctypes.c_ulong(0)
        rc = ws2.WSAIoctl(s.fileno(), SIO_UDP_CONNRESET, ctypes.byref(flag), ctypes.sizeof(flag),
                          None, 0, ctypes.byref(ret), None, None)
        if rc != 0:
            s.close()
            return {"connreset_disabled": disable, "result": f"WSAIoctl_failed:{ws2.WSAGetLastError()}"}
    s.settimeout(1.0)
    port = closed_port()
    s.sendto(b"x", ("127.0.0.1", port))
    try:
        s.recvfrom(64)
        out = "received"
    except ConnectionResetError as e:
        out = f"ConnectionResetError:{getattr(e, 'winerror', None)}"
    except socket.timeout:
        out = "timeout"
    finally:
        s.close()
    return {"connreset_disabled": disable, "result": out}


def main() -> int:
    for d in (False, True):
        print(json.dumps(trial(d), ensure_ascii=False))
    return 0


if __name__ == "__main__":
    sys.exit(main())
