"""PE 디버그 디렉터리의 RSDS(CodeView) 기록에서 PDB 경로를 읽어, 파일 이름뿐인지 검사 (R6 S1, M-8).

  python -I -X utf8 tools/check_pe_pdb.py <exe> [<exe> ...]

MSVC 링커는 PDB 의 절대 경로를 PE 디버그 디렉터리에 박을 수 있고, rustc 의 --remap-path-prefix 는 이것을
덮지 못한다(rustc book "Remap source paths" 의 Caveats). 경로 구분자(`\\`·`/`)나 드라이브 표기가 들어 있으면
실패 — 그때의 대응은 링크 인자 `/PDBALTPATH:%_PDB%`. 디버그 디렉터리가 없으면(기록 0개) 통과다.
경로 값은 출력하지 않는다(종류와 개수만).

종료 코드: 0 = 전부 파일 이름뿐(또는 기록 없음), 1 = 경로가 든 기록 있음, 2 = 사용 오류(PE 가 아님·파일 없음)
"""

import struct
import sys

IMAGE_DEBUG_TYPE_CODEVIEW = 2
DEBUG_DIRECTORY_INDEX = 6


class NotPeError(ValueError):
    pass


def _u16(data, off):
    return struct.unpack_from("<H", data, off)[0]


def _u32(data, off):
    return struct.unpack_from("<I", data, off)[0]


def rsds_paths(data):
    """PE 바이트열에서 RSDS 기록의 PDB 경로 목록(디코드한 문자열). 기록이 없으면 []. PE 가 아니면 NotPeError."""
    try:
        if data[:2] != b"MZ":
            raise NotPeError("MZ 헤더 없음")
        pe = _u32(data, 0x3C)
        if data[pe:pe + 4] != b"PE\0\0":
            raise NotPeError("PE 서명 없음")
        nsections = _u16(data, pe + 6)
        opt_size = _u16(data, pe + 20)
        opt = pe + 24
        magic = _u16(data, opt)
        if magic == 0x20B:
            dirs = opt + 112
        elif magic == 0x10B:
            dirs = opt + 96
        else:
            raise NotPeError("알 수 없는 optional header")
        ndirs = _u32(data, dirs - 4)
        if ndirs <= DEBUG_DIRECTORY_INDEX:
            return []
        dbg_rva = _u32(data, dirs + 8 * DEBUG_DIRECTORY_INDEX)
        dbg_size = _u32(data, dirs + 8 * DEBUG_DIRECTORY_INDEX + 4)
        if dbg_rva == 0 or dbg_size == 0:
            return []
        sections = []
        sec = opt + opt_size
        for i in range(nsections):
            base = sec + 40 * i
            vsize, vaddr, rawsize, rawptr = struct.unpack_from("<IIII", data, base + 8)
            sections.append((vaddr, max(vsize, rawsize), rawptr))

        def to_offset(rva):
            for vaddr, size, rawptr in sections:
                if vaddr <= rva < vaddr + size:
                    return rawptr + (rva - vaddr)
            raise NotPeError("RVA 가 구역 밖")

        start = to_offset(dbg_rva)
        paths = []
        for i in range(dbg_size // 28):
            entry = start + 28 * i
            kind = _u32(data, entry + 12)
            size = _u32(data, entry + 16)
            raw = _u32(data, entry + 24)
            if kind != IMAGE_DEBUG_TYPE_CODEVIEW or size < 24:
                continue
            blob = data[raw:raw + size]
            if blob[:4] != b"RSDS":
                continue
            name = blob[24:].split(b"\0", 1)[0]
            paths.append(name.decode("utf-8", errors="replace"))
        return paths
    except struct.error as exc:
        raise NotPeError("PE 구조가 잘림") from exc


def has_directory_part(pdb_path):
    """경로 구분자나 드라이브 표기가 있으면 True(= 파일 이름뿐이 아니다)."""
    return "\\" in pdb_path or "/" in pdb_path or (len(pdb_path) > 1 and pdb_path[1] == ":")


def main(argv=None):
    argv = list(sys.argv[1:] if argv is None else argv)
    if not argv:
        print("[사용 오류] 검사할 exe 를 주세요", file=sys.stderr)
        return 2
    bad = 0
    for target in argv:
        try:
            with open(target, "rb") as fh:
                data = fh.read()
            paths = rsds_paths(data)
        except (OSError, NotPeError) as exc:
            print(f"[사용 오류] 읽지 못함 또는 PE 아님: {exc.__class__.__name__}", file=sys.stderr)
            return 2
        with_dir = [p for p in paths if has_directory_part(p)]
        name = target.replace("\\", "/").rsplit("/", 1)[-1]
        print(f"{name}: RSDS 기록 {len(paths)}개, 폴더가 든 것 {len(with_dir)}개")
        bad += len(with_dir)
    return 1 if bad else 0


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    sys.stderr.reconfigure(encoding="utf-8", errors="replace")
    sys.exit(main())
