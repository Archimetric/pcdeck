"""정리 경로 검사기 (R3-T6, MASTERPLAN-R3 D-9 — AC-28 의 저장공간판).

제품 소스(crates/, ui/ — tests/ 폴더와 #[cfg(test)] 블록 포함. 시험 코드도 지우지 않는다)에서
파일을 지우거나 옮기거나 속성을 쓰는 호출이 허용 위치에만 있는지, 그 위험한 공개 함수의 호출자가
D-9 가 정한 파일뿐인지 본다. 시험 코드에는 면제가 없다(`#[cfg(test)]` 로 감싸도 같은 규칙).

검사 규칙 (D-9 번호):
  ① 삭제 계열 — remove_file·remove_dir·remove_dir_all·DeleteFile*·RemoveDirectory*·FileDispositionInfo*·
     FILE_FLAG_DELETE_ON_CLOSE·NtDeleteFile·SHFileOperation·IFileOperation·MOVEFILE_DELAY_UNTIL_REBOOT
     → 허용 = storage/fsops/remove.rs 1곳
  ② 이동·복사 계열 — fs::rename·fs::copy·MoveFile*·CopyFile*·ReplaceFile* (+ 이름 바꾸기 클래스 FileRenameInfo*)
     → 허용 = storage/fsops/move.rs + safemode/mod.rs 의 fs::rename 1건(설정 임시 파일 교체)
       + claude/hookcfg/fileio.rs 의 ReplaceFile 2건(가져오기 1 + 호출 1, R4-T5a — Claude 설정 파일 원자 교체)
     MOVEFILE_REPLACE_EXISTING 은 허용 0곳(move.rs 안에서도 안 됨 — 덮어쓰기 없는 이동만)
  ③ 속성 쓰기 — SetFileAttributes* → 허용 = storage/fsops/attrs.rs · cloud/online_only.rs
  ④ 호출 그래프(이름 기준) — remove_regenerable 호출자 = storage/exec/regenerable.rs,
     remove_verified_duplicate 호출자 = storage/quarantine/{move,restore}.rs,
     purge_quarantined 호출자 = storage/quarantine/purge.rs. 증서 타입(RegenerableProof·
     VerifiedDuplicateProof·PurgeProof)의 생성 구문(`Type {`·`Type::…`·`Type(`·`impl … Type`)이 지정 파일 밖에 있으면 실패.
  ⓖ 원격 처리기 자리(ipc/peer*)에서 storage::exec 를 쓰면 실패(R5b 대비).
  D-9 목록 밖 보강 2종: SetFileInformationByHandle 자체(클래스를 숫자로 넘겨 FileDispositionInfo* 이름 검사를
     피하는 길을 막음 → 허용 = remove.rs·move.rs·attrs.rs), 이름 바꾸기 클래스 FileRenameInfo*.

별칭·숨김 처리(제품 소스 .rs 만 — 주석은 지우고 문자열은 남긴다):
  - 삭제·Windows 이름은 이름 자체를 찾으므로 `use … as 별칭`·경로 호출·`use …::*` 뒤의 맨 이름·매크로 본문·
    GetProcAddress 에 넘기는 문자열 리터럴도 걸린다(별칭을 만든 `use` 줄이 걸림).
  - 흔한 이름 rename·copy 는 `use` 트리를 풀어 fs 모듈 별칭(`use std::fs as f; f::rename`),
    함수 별칭(`use std::fs::{rename as mv}`), 글롭(`use std::fs::*; copy(..)`)을 따라간다.

허용 목록 규칙: ALLOWED 에 (키, 파일, 최대 건수, 사유). 키 = 계열(delete/move/attrs/setinfo) 또는 패턴 이름.
최대 건수가 있으면 그 수를 넘는 건은 실패. 쓰이지 않는 허용 항목은 경고. 조용히 넓히지 않는다 — 항목마다 사유.

한계 (숨기지 않음): 이름 조립(문자열 이어붙이기)·`GetProcAddress` 에 조립한 이름·셸 위임(cmd/PowerShell 의 del·
Remove-Item)·Rust 의 set_permissions/File::set_len 같은 D-9 목록 밖 호출·`pub use … as 새이름` 으로 허용 파일에서
내보낸 별칭의 호출은 못 잡는다. 호출 그래프는 이름 기준이다. → CTO 마무리 검증에서 remove.rs 의 공개 함수 목록과
호출자를 눈으로 확인(D-9 한계). 비-Rust 파일(ui 등)은 주석을 벗기지 않고 원문 이름만 찾는다.

실행:  python -I -X utf8 tools/check_cleanup_paths.py                 (저장소 crates/, ui/)
       python -I -X utf8 tools/check_cleanup_paths.py --root DIR      (그 폴더 전체 — 대조군용. 경로 기준 = DIR)
       python -I -X utf8 tools/check_cleanup_paths.py --controls      (tools/fixtures/cleanup 의 음성·양성 대조군)
       python -I -X utf8 tools/check_cleanup_paths.py --show-allowed  (허용 목록과 사유 출력)
종료 코드: 0 = 통과, 1 = 위반 발견 / 대조군 실패, 2 = 실행 오류
Python 표준 라이브러리만 쓴다.
"""

import argparse
import bisect
import collections
import os
import pathlib
import re
import sys

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
sys.stderr.reconfigure(encoding="utf-8", errors="replace")

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent
FIXTURES = pathlib.Path(__file__).resolve().parent / "fixtures" / "cleanup"
DEFAULT_ROOTS = ["crates", "ui"]
SKIP_DIRS = {"target", ".git", "node_modules", "__pycache__", "_quarantine", "out", "dist"}
OTHER_SUFFIXES = {".js", ".ts", ".html", ".ps1", ".cmd", ".bat", ".py", ".c", ".h"}

S = "crates/pcdeck-core/src/"

# 규칙 이름 (출력·대조군 기대값에 쓴다)
R_DELETE = "삭제"
R_MOVE = "이동·복사"
R_REPLACE = "덮어쓰기 이동"
R_ATTRS = "속성 쓰기"
R_SETINFO = "SetFileInformationByHandle"
R_GRAPH = "호출 그래프"
R_PROOF = "증서 생성"
R_PEER = "원격 처리기"
FAMILY_RULE = {"delete": R_DELETE, "move": R_MOVE, "replace": R_REPLACE, "attrs": R_ATTRS, "setinfo": R_SETINFO}

# (계열, 패턴 이름, 정규식, 근거)
PATTERNS = [
    ("delete", "remove_file", re.compile(r"\bremove_file\b"), "D-9 ①"),
    ("delete", "remove_dir", re.compile(r"\bremove_dir\b"), "D-9 ①"),
    ("delete", "remove_dir_all", re.compile(r"\bremove_dir_all\b"), "D-9 ①"),
    ("delete", "DeleteFile", re.compile(r"\bDeleteFile(?:Transacted)?[AW]?\b"), "D-9 ①"),
    ("delete", "RemoveDirectory", re.compile(r"\bRemoveDirectory(?:Transacted)?[AW]?\b"), "D-9 ①"),
    ("delete", "FileDispositionInfo", re.compile(r"\b(?:FileDispositionInfo\w*|FILE_DISPOSITION_(?:INFO|FLAG)\w*)"), "D-9 ①"),
    ("delete", "DELETE_ON_CLOSE", re.compile(r"\bFILE_(?:FLAG_)?DELETE_ON_CLOSE\b"), "D-9 ①"),
    ("delete", "NtDeleteFile", re.compile(r"\b(?:Nt|Zw)DeleteFile\b"), "D-9 ①"),
    ("delete", "SHFileOperation", re.compile(r"\bSHFileOperation[AW]?\b"), "D-9 ①"),
    ("delete", "IFileOperation", re.compile(r"\bIFileOperation\b"), "D-9 ①"),
    ("delete", "MOVEFILE_DELAY_UNTIL_REBOOT", re.compile(r"\bMOVEFILE_DELAY_UNTIL_REBOOT\b"), "D-9 ① (재부팅 때 삭제)"),
    ("delete", "SHEmptyRecycleBin", re.compile(r"\bSHEmptyRecycleBin[AW]?\b"),
     "R12-T5 휴지통 비우기(되돌릴 수 없는 삭제) — 허용 = storage/exec/recycle.rs 1곳"),
    ("move", "fs::rename", re.compile(r"\bfs\s*::\s*rename\b"), "D-9 ②"),
    ("move", "fs::copy", re.compile(r"\bfs\s*::\s*copy\b"), "D-9 ②"),
    ("move", "MoveFile", re.compile(r"\bMoveFile(?:Ex|WithProgress|Transacted)?[AW]?\b"), "D-9 ②"),
    ("move", "CopyFile", re.compile(r"\bCopyFile(?:Ex|2|Transacted)?[AW]?\b"), "D-9 ②"),
    ("move", "FileRenameInfo", re.compile(r"\b(?:FileRenameInfo\w*|FILE_RENAME_INFO\w*)"), "D-9 ② 이름 바꾸기 클래스"),
    ("move", "ReplaceFile", re.compile(r"\bReplaceFile[AW]?\b"), "D-9 ② 교체 계열 — 대상 파일을 다른 파일로 바꿔 끼움(R4-T3 후속, R4-T5a)"),
    ("replace", "MOVEFILE_REPLACE_EXISTING", re.compile(r"\bMOVEFILE_REPLACE_EXISTING\b"), "D-9 ② 허용 0곳"),
    ("attrs", "SetFileAttributes", re.compile(r"\bSetFileAttributes(?:Transacted)?[AW]?\b"), "D-9 ③"),
    ("setinfo", "SetFileInformationByHandle", re.compile(r"\bSetFileInformationByHandle\b"), "D-9 보강 — 클래스 숫자 우회 차단"),
]

_DEL_FILE = S + "storage/fsops/remove.rs"
_MOVE_FILE = S + "storage/fsops/move.rs"
_ATTR_FILE = S + "storage/fsops/attrs.rs"

# (키 = 계열 또는 패턴 이름, 파일, 최대 건수(None = 제한 없음), 사유)
ALLOWED = [
    ("delete", _DEL_FILE, None, "D-9 ① 삭제 호출 유일 위치(공개 함수 3개, 증서를 인자로만 받음)"),
    ("move", _MOVE_FILE, None, "D-9 ② 이동·복사 유일 위치(덮어쓰기 플래그 없음)"),
    ("fs::rename", S + "safemode/mod.rs", 1, "D-9 ② 기존 허용 — 안전 모드 설정 임시 파일 교체 1곳(tmp 쓰기 뒤 rename)"),
    ("fs::rename", S + "history/file.rs", 1,
     "R7 S7 F-11.2 CSV 내보내기 — 같은 폴더에 방금 만든 자기 임시 파일을 사용자가 저장 대화상자에서 고른 이름으로 바꿈 1곳"
     "(덮어쓰기는 대화상자 FOS_OVERWRITEPROMPT 확인, 데이터 폴더 안 경로 거부). CTO 결정 2026-11-19 [위임]"),
    ("ReplaceFile", S + "claude/hookcfg/fileio.rs", 2,
     "R4-T3 D-5 ④ Claude 사용자 설정 파일을 같은 폴더 임시 파일로 원자 교체 — `use` 가져오기 1 + `replace` 호출 1(백업 없음, 플래그 0)"),
    ("ReplaceFile", "crates/pcdeck-core/tests/claude_hookcfg_faults.rs", 1,
     "시험 — hookcfg 정적 검사의 패턴 문자열 \"ReplaceFileW(\" (호출 아님)"),
    ("ReplaceFile", "crates/pcdeck-core/tests/claude_sessions.rs", 3,
     "시험 — AC-21 정적 검사의 허용 목록·패턴 문자열 2 + 음성 대조군 주입 문자열 1 (호출 아님)"),
    ("attrs", _ATTR_FILE, None, "D-9 ③ 읽기 전용 해제 대체 경로"),
    ("attrs", S + "cloud/online_only.rs", None, "D-9 ③ 클라우드 온라인 전용(UNPINNED) 속성 쓰기"),
    ("setinfo", _DEL_FILE, None, "보강: FileDispositionInfoEx 삭제 클래스는 remove.rs 에서만"),
    ("setinfo", _MOVE_FILE, None, "보강: 이름 바꾸기 클래스는 move.rs 에서만"),
    ("setinfo", _ATTR_FILE, None, "보강: 기본 정보(속성) 쓰기는 attrs.rs 에서만"),
    # --- 기존 저장소의 정당한 사용 (R3-T6 에서 사유와 함께 명시 — 넓히지 않음, 파일·건수 고정) ---
    ("fs::copy", "crates/pcdeck-core/tests/modes_real.rs", 1, "시험 도우미 — 현재 실행 파일을 임시 이름으로 복사해 모드 시험용 프로세스 대역을 만든다(사용자 파일·정리 대상 아님)"),
    ("fs::copy", "crates/pcdeck-core/tests/optimize_real.rs", 1, "시험 도우미 — 현재 실행 파일을 임시 이름으로 복사해 일괄 최적화 시험용 프로세스 대역을 만든다"),
    ("fs::copy", "crates/pcdeck-core/tests/optimize_real_crash.rs", 1, "시험 도우미 — 위와 같음(중단 반증 시험)"),
    ("fs::copy", "crates/pcdeck-core/tests/optimize_real_recheck.rs", 1, "시험 도우미 — 위와 같음(재확인 시험)"),
    ("fs::copy", "crates/pcdeck-core/tests/protect.rs", 1, "시험 도우미 — 하드 링크가 안 될 때 시험용 보호 대상 실행 파일 복사 폴백"),
    ("fs::copy", "crates/pcdeck-core/tests/optimize_real_protect.rs", 1, "시험 도우미 — 위와 같음(보호 목록 시험)"),
    ("fs::rename", "crates/pcdeck-core/tests/storage_quarantine.rs", 1,
     "R-045 G3 지적 6 시험 — 원본 정리 도중 사용자가 시험 트리 안 파일을 항목 폴더로 옮겨 넣는 동작을 흉내(옮긴 파일이 남는지 확인). CTO 결정 2026-12-11"),
    ("fs::copy", "crates/pcdeck-core/tests/storage_quarantine.rs", 1,
     "R-045 G3 지적 6 시험 — 위와 같은 시점에 시험 트리 안 파일을 복사해 넣는 동작을 흉내(복사한 파일이 남는지 확인). CTO 결정 2026-12-11"),
    # --- R6 S4 업데이트 설치 파일(SPEC-R6 §4.6 `[M-6]` `[R-5]`) — 한 파일(update/files.rs), 건수 고정. CTO 결정 2026-11-20 [위임] SPEC-R6 §4.6 ---
    ("delete", S + "update/files.rs", 1,
     "R6 S4 SPEC-R6 §4.6 업데이트 폴더(데이터 폴더\\updates\\) 정리 — 비재귀·이름 `pcdeck-setup-<x.y.z>.exe(.part)` 이고 재분석 지점 아닌 "
     "파일 중 현재 버전 이하와 `.part`, 실패한 내려받기의 `.part`, 같은 버전의 지난 준비 파일. 삭제 호출 1곳(`remove_own` — 재분석 지점·폴더 "
     "거부). CTO 결정 2026-11-20 [위임] SPEC-R6 §4.6"),
    ("FileRenameInfo", S + "update/files.rs", 5,
     "R6 S4 SPEC-R6 §4.6 `.part` → `.exe` 이름 바꾸기를 **쥔 핸들로**(읽기·삭제 권한, 공유 READ 만 — 대조한 바이트 = 실행할 바이트) — "
     "`use` 가져오기 2(FILE_RENAME_INFO·FileRenameInfo) + 구조체 머리 크기 1 + 버퍼 형 변환 1 + 호출 인자 1. 덮어쓰기 없음"
     "(ReplaceIfExists=false). CTO 결정 2026-11-20 [위임] SPEC-R6 §4.6"),
    ("setinfo", S + "update/files.rs", 2,
     "R6 S4 위 이름 바꾸기의 SetFileInformationByHandle — `use` 가져오기 1 + 호출 1(클래스 = FileRenameInfo 만). CTO 결정 2026-11-20 [위임] SPEC-R6 §4.6"),
    ("SHEmptyRecycleBin", S + "storage/exec/recycle.rs", 2,
     "R12-T5 SPEC-R12 D-8·M-8 휴지통 실행기 — `use` 가져오기 1 + 호출 1(미리본 고정 드라이브의 루트 인자 `X:\\` 만, NULL·빈 문자열 "
     "금지, 위험 확인 토큰·실행 직전 재질의 뒤). 시험은 가짜 뒷단만"),
    ("delete", "crates/pcdeck-core/tests/common/test_dir.rs", 2,
     "R-018 시험 도우미 — 시험이 자기 세션에서 등록한 %TEMP%\\pcdeck* 임시 폴더만 정리(quarantine-doctrine §1 면제, docs/dev/BUILD-TEST-HYGIENE.md)"),
    # --- R6 S5 자체 설치기 (pcdeck-setup) — 설치기의 파일 변경은 이 한 파일에만 ---
    ("delete", "crates/pcdeck-setup/src/fsops.rs", None,
     "R6 S5 설치기 삭제 위치 3곳: ① 제거 ⑥ — 설치 폴더(알려진 폴더로 다시 구함)에서 설치 목록 이름이면서 SHA-256 이 같은 파일·"
     "pending_old·목록 파일·빈 설치 폴더만(같은 핸들로 대조 후 FileDispositionInfo, 재분석 지점은 열어서 확인만 하고 손대지 않음) "
     "② 설치·업데이트 ③ — 교체 뒤 남은 .<이름>.pcdeck-old ③ 설치·업데이트 실패 정리 — .<이름>.pcdeck-new·되돌린 목록 파일, "
     "그리고 제거 ④ 우리 pcdeck.exe 를 가리키는 시작 메뉴 바로 가기. CTO 결정 2026-11-20 [위임] SPEC-R6 §2"),
    ("move", "crates/pcdeck-setup/src/fsops.rs", None,
     "R6 S5 설치기 — 설치 폴더 안 이름 바꾸기(.pcdeck-new → 제 이름, 제 이름 → .pcdeck-old, 되돌리기 역방향, 덮어쓰지 않음)와 "
     "제거 ⑤ 설치기를 방금 만든 %TEMP%\\pcdeck-uninstall-<임의> 새 폴더로 복사(대상 있으면 실패). CTO 결정 2026-11-20 [위임] SPEC-R6 §2"),
    ("MOVEFILE_REPLACE_EXISTING", "crates/pcdeck-setup/src/fsops.rs", 2,
     "R6 S5 설치 목록 원자 교체 [R-11] — 같은 폴더 임시 파일 → install-manifest.json 하나(가져오기 1 + 호출 1). "
     "CTO 결정 2026-11-20 [위임] SPEC-R6 §1"),
    ("setinfo", "crates/pcdeck-setup/src/fsops.rs", 2,
     "R6 S5 설치기 — 해시를 대조한 그 핸들로 지우기(FileDispositionInfo, 가져오기 1 + 호출 1). CTO 결정 2026-11-20 [위임] SPEC-R6 §2"),
]

# ④ 호출 그래프: 이름 → (호출 허용 파일, 정의 파일, `use` 만 허용되는 내보내기 파일)
CALL_RULES = {
    "remove_regenerable": (
        {S + "storage/exec/regenerable.rs"},
        {_DEL_FILE},
        {S + "storage/fsops/mod.rs", S + "storage/mod.rs"},
    ),
    "remove_verified_duplicate": (
        {S + "storage/quarantine/move.rs", S + "storage/quarantine/restore.rs"},
        {_DEL_FILE},
        {S + "storage/fsops/mod.rs", S + "storage/mod.rs"},
    ),
    "purge_quarantined": (
        {S + "storage/quarantine/purge.rs"},
        {_DEL_FILE},
        {S + "storage/fsops/mod.rs", S + "storage/mod.rs"},
    ),
}

# ④ 증서 타입 → 생성·impl 이 허용되는 파일(정의 파일 remove.rs 포함 — 필드 접근자 impl)
PROOF_FILES = {
    "RegenerableProof": {S + "storage/rules.rs", _DEL_FILE},
    "VerifiedDuplicateProof": {S + "storage/quarantine/move.rs", S + "storage/quarantine/restore.rs", _DEL_FILE},
    "PurgeProof": {S + "storage/quarantine/purge.rs", _DEL_FILE},
}

# ⓖ 원격 처리기 자리: (경로 정규식, 금지 정규식, 근거)
PEER_PATH = re.compile(r"(?:^|/)ipc/peer")
PEER_BAN = re.compile(r"\bstorage\s*::\s*(?:exec\b|\{[^}]*\bexec\b)")

Hit = collections.namedtuple("Hit", "rel line rule name why text tag family")


# ---------------------------------------------------------------- Rust 어휘 분석 (주석 제거)
_TOK = re.compile(
    r"""(?P<lc>//[^\n]*)|(?P<bc>/\*)|(?P<raw>\bb?r(?P<h>\#*)")|(?P<str>b?"(?:\\.|[^"\\])*")|(?P<chr>'(?:\\.[^'\n]*?|[^\\'\n])')""",
    re.S,
)
_BLANK = re.compile(r"[^\n]")


def _blank(seg):
    return _BLANK.sub(" ", seg)


def lex(text):
    """(code, skel) 를 돌려준다. 둘 다 text 와 같은 길이. code = 주석만 공백으로, skel = 주석·문자열·문자 리터럴 전부 공백으로."""
    code, skel = [], []
    pos, n = 0, len(text)
    while True:
        m = _TOK.search(text, pos)
        if not m:
            code.append(text[pos:])
            skel.append(text[pos:])
            break
        gap = text[pos:m.start()]
        code.append(gap)
        skel.append(gap)
        if m.group("lc") is not None:
            seg = text[m.start():m.end()]
            code.append(_blank(seg))
            skel.append(_blank(seg))
            pos = m.end()
        elif m.group("bc") is not None:
            depth, j = 1, m.end()
            while j < n and depth > 0:
                two = text[j:j + 2]
                if two == "/*":
                    depth += 1
                    j += 2
                elif two == "*/":
                    depth -= 1
                    j += 2
                else:
                    j += 1
            seg = text[m.start():j]
            code.append(_blank(seg))
            skel.append(_blank(seg))
            pos = j
        elif m.group("raw") is not None:
            closing = '"' + "#" * len(m.group("h"))
            j = text.find(closing, m.end())
            j = n if j < 0 else j + len(closing)
            seg = text[m.start():j]
            code.append(seg)
            skel.append(_blank(seg))
            pos = j
        else:  # str, chr
            seg = text[m.start():m.end()]
            code.append(seg)
            skel.append(_blank(seg))
            pos = m.end()
    return "".join(code), "".join(skel)


# ---------------------------------------------------------------- use 트리 풀기
_USE = re.compile(r"(?<![\w:.])(?:pub\s*(?:\([^)]*\))?\s+)?use\s+([^;]*);")
_USE_TOK = re.compile(r"r#\w+|\w+|::|[{},*]")


def _tree(tok, i, prefix, out):
    path = list(prefix)
    while i < len(tok):
        t = tok[i]
        if t == "::":
            i += 1
        elif t == "{":
            i += 1
            while i < len(tok) and tok[i] != "}":
                if tok[i] == ",":
                    i += 1
                else:
                    i = _tree(tok, i, path, out)
            return i + 1
        elif t == "*":
            out.append((path + ["*"], None))
            return i + 1
        elif t == "as":
            out.append((path, tok[i + 1] if i + 1 < len(tok) else None))
            return i + 2
        elif t in (",", "}"):
            break
        else:
            path.append(t)
            i += 1
    if len(path) > len(prefix):
        out.append((path, None))
    return i


def parse_use(body):
    """use 본문을 [(경로 조각 목록, 별칭 또는 None)] 로 푼다."""
    tok = _USE_TOK.findall(body)
    out, i = [], 0
    while i < len(tok):
        if tok[i] in (",", "}"):
            i += 1
        else:
            i = _tree(tok, i, [], out)
    return out


# ---------------------------------------------------------------- #[cfg(test)] 범위
_CFG_TEST = re.compile(r"#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]")
_ATTR = re.compile(r"\s*#\s*!?\s*\[")


def _match_close(skel, i, open_c, close_c):
    depth = 0
    for j in range(i, len(skel)):
        c = skel[j]
        if c == open_c:
            depth += 1
        elif c == close_c:
            depth -= 1
            if depth == 0:
                return j
    return len(skel) - 1


def cfg_test_ranges(skel):
    ranges = []
    for m in _CFG_TEST.finditer(skel):
        i = m.end()
        while True:  # 이어지는 다른 속성 건너뛰기
            am = _ATTR.match(skel, i)
            if not am:
                break
            i = _match_close(skel, am.end() - 1, "[", "]") + 1
        j = i
        while j < len(skel) and skel[j] not in "{;":
            j += 1
        end = _match_close(skel, j, "{", "}") if j < len(skel) and skel[j] == "{" else j
        ranges.append((m.start(), end))
    return ranges


# ---------------------------------------------------------------- 파일 하나 분석
_PRE_DEF = re.compile(r"\b(?:struct|enum|type|trait|union)\s+$")
_PRE_IMPL = re.compile(r"\bimpl\b[^;{}]*$")
_PRE_FN = re.compile(r"\bfn\s+$")


def _proof_hits(skel, name):
    """증서 타입의 생성·impl 위치(오프셋, 종류). 타입으로만 쓰이는 곳(인자·필드·반환형)은 보지 않는다."""
    found = []
    for m in re.finditer(rf"\b{name}\b", skel):
        before = skel[max(0, m.start() - 120):m.start()]
        after = skel[m.end():m.end() + 40]
        stripped = before.rstrip()
        if _PRE_DEF.search(before):
            continue
        if _PRE_IMPL.search(before):
            found.append((m.start(), "impl"))
        elif re.match(r"\s*::\s*[A-Za-z_]", after):
            found.append((m.start(), "::함수"))
        elif re.match(r"\s*\{", after) and not stripped.endswith("->"):
            found.append((m.start(), "구조체 리터럴"))
        elif re.match(r"\s*\(", after) and not _PRE_FN.search(before):
            found.append((m.start(), "튜플 구조체"))
    return found


def analyze_file(rel, text):
    """반환: (sink 후보 [Hit], 규칙 위반 [Hit]). sink 후보는 허용 목록으로 걸러지기 전 상태."""
    is_rs = rel.endswith(".rs")
    lines = text.split("\n")
    starts = [0]
    for m in re.finditer("\n", text):
        starts.append(m.end())

    def line_of(off):
        return bisect.bisect_right(starts, off)

    if is_rs:
        code, skel = lex(text)
        ranges = cfg_test_ranges(skel)
    else:
        code = skel = text
        ranges = []
    in_tests_dir = "tests" in rel.split("/")[:-1]

    def tag(off):
        if in_tests_dir or any(a <= off <= b for a, b in ranges):
            return " (시험 코드 — 면제 없음)"
        return ""

    def mk(off, rule, name, why, family=None):
        ln = line_of(off)
        return Hit(rel, ln, rule, name, why, lines[ln - 1].strip()[:120], tag(off), family)

    sinks, rules = [], []
    seen = set()

    def add_sink(off, family, name, why):
        if (off, name) not in seen:
            seen.add((off, name))
            sinks.append(mk(off, FAMILY_RULE[family], name, why, family))

    for family, name, rx, why in PATTERNS:
        for m in rx.finditer(code):
            add_sink(m.start(), family, name, why)

    if not is_rs:
        return sinks, rules

    # use 트리: fs 함수 import, fs 모듈 별칭, fs 글롭
    mod_aliases, glob = set(), False
    for um in _USE.finditer(skel):
        for path, alias in parse_use(um.group(1)):
            p = path[:-1] if path and path[-1] == "self" else path
            if len(p) >= 2 and p[-2] == "fs" and p[-1] in ("rename", "copy"):
                add_sink(um.start(), "move", f"fs::{p[-1]}", "D-9 ② (use 로 가져옴)")
            elif len(p) >= 2 and p[-2] == "fs" and p[-1] == "*":
                glob = True
            elif p and p[-1] == "fs" and alias and alias != "fs":
                mod_aliases.add(alias)
    if mod_aliases:
        rx = re.compile(r"\b(?:%s)\s*::\s*(rename|copy)\b" % "|".join(map(re.escape, sorted(mod_aliases))))
        for m in rx.finditer(skel):
            add_sink(m.start(), "move", f"fs::{m.group(1)}", "D-9 ② (fs 모듈 별칭)")
    if glob:
        for m in re.finditer(r"(?<![\w:.])(rename|copy)\s*\(", skel):
            if not _PRE_FN.search(skel[max(0, m.start() - 20):m.start()]):
                add_sink(m.start(), "move", f"fs::{m.group(1)}", "D-9 ② (use std::fs::* 뒤의 맨 이름)")

    use_spans = [(um.start(1), um.end(1)) for um in _USE.finditer(skel)]
    use_starts = [a for a, _ in use_spans]

    def in_use(off):
        i = bisect.bisect_right(use_starts, off) - 1
        return i >= 0 and use_spans[i][0] <= off < use_spans[i][1]

    # ④ 호출 그래프
    for name, (callers, definers, reexport) in CALL_RULES.items():
        if rel in callers or rel in definers:
            continue
        # 문자열 속 이름(속성 문구·메시지)은 호출이 아니므로 skel(주석·문자열 제거본)에서 찾는다
        for m in re.finditer(rf"\b{name}\b", skel):
            if in_use(m.start()) and rel in reexport:
                continue
            ok_callers = ", ".join(sorted(c.replace(S, "") for c in callers))
            rules.append(mk(m.start(), R_GRAPH, name, f"D-9 ④ 호출자는 {ok_callers} 뿐", None))

    # ④ 증서 생성
    for name, files in PROOF_FILES.items():
        if rel in files:
            continue
        for off, kind in _proof_hits(skel, name):
            rules.append(mk(off, R_PROOF, f"{name} {kind}", "D-9 ④ 생성은 " + ", ".join(sorted(f.replace(S, "") for f in files)) + " 뿐", None))

    # ⓖ 원격 처리기
    if PEER_PATH.search(rel):
        for m in PEER_BAN.finditer(code):
            rules.append(mk(m.start(), R_PEER, "storage::exec", "D-9 ⓖ 원격 처리기는 정리 실행을 부르지 않는다(R5b)", None))

    return sinks, rules


# ---------------------------------------------------------------- 허용 목록 적용 + 폴더 훑기
def apply_allowed(sinks):
    """반환: (위반 [Hit], 쓰인 허용 키 집합 {(키, 파일)})."""
    table = {}
    for key, f, mx, why in ALLOWED:
        table[(key, f)] = mx
    counts = collections.Counter()
    used = set()
    bad = []
    for h in sorted(sinks, key=lambda x: (x.rel, x.line)):
        allowed = False
        over = False
        for key in (h.family, h.name):
            if (key, h.rel) in table:
                mx = table[(key, h.rel)]
                if mx is None or counts[(key, h.rel)] < mx:
                    counts[(key, h.rel)] += 1
                    used.add((key, h.rel))
                    allowed = True
                    break
                over = True
        if not allowed:
            bad.append(h._replace(why=h.why + (" — 허용 건수 초과" if over else "")))
    return bad, used


def iter_files(root):
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames[:] = sorted(d for d in dirnames if d not in SKIP_DIRS)
        for name in sorted(filenames):
            p = pathlib.Path(dirpath) / name
            if p.suffix.lower() == ".rs" or p.suffix.lower() in OTHER_SUFFIXES:
                yield p


def analyze_roots(roots, base):
    """반환: (위반 [Hit], 쓰인 허용 키 집합, 읽은 파일 수)."""
    sinks, rules, files = [], [], 0
    for root in roots:
        if not root.exists():
            continue
        for path in iter_files(root):
            rel = path.relative_to(base).as_posix() if path.is_relative_to(base) else path.as_posix()
            try:
                text = path.read_text(encoding="utf-8", errors="replace")
            except OSError as e:
                raise RuntimeError(f"읽기 실패 {path}: {e}")
            s, r = analyze_file(rel, text)
            sinks += s
            rules += r
            files += 1
    bad, used = apply_allowed(sinks)
    allv = bad + rules
    allv.sort(key=lambda h: (h.rel, h.line, h.rule))
    return allv, used, files


def format_hit(h):
    return f"  {h.rel}:{h.line}  {h.rule}: {h.name} ({h.why}){h.tag}  | {h.text}"


# ---------------------------------------------------------------- 대조군 (tools/fixtures/cleanup)
# (고정 입력 폴더 이름, 검출돼야 할 규칙 집합, 설명) — 앞의 7종이 D-9 가 정한 필수 음성 대조군
CORE_CONTROLS = [
    ("a_cloud_remove_file", {R_DELETE}, "ⓐ cloud/ 에 std::fs::remove_file"),
    ("b_ipc_calls_regenerable", {R_GRAPH}, "ⓑ ipc/ 에서 remove_regenerable 호출"),
    ("c_proof_forged", {R_PROOF}, "ⓒ 규칙 밖 파일에서 RegenerableProof 생성"),
    ("d_windows_path_delete", {R_DELETE}, "ⓓ windows::Win32::Storage::FileSystem::DeleteFileW 경로 호출"),
    ("e_replace_existing", {R_REPLACE}, "ⓔ MOVEFILE_REPLACE_EXISTING (move.rs 안에서도)"),
    ("f_test_remove_dir_all", {R_DELETE}, "ⓕ 시험 코드(tests/)의 remove_dir_all"),
    ("g_peer_calls_exec", {R_PEER}, "ⓖ 원격 처리기 자리(ipc/peer*)에서 storage::exec 사용"),
]
EXTRA_CONTROLS = [
    ("h_move_outside", {R_MOVE}, "허용 밖 이동·복사(MoveFileExW·CopyFileExW·fs::copy)"),
    ("i_attrs_outside", {R_ATTRS}, "허용 밖 속성 쓰기(SetFileAttributesW)"),
    ("j_setinfo_outside", {R_SETINFO, R_DELETE}, "허용 밖 SetFileInformationByHandle + 삭제 클래스(클래스 숫자 우회 포함)"),
    ("k_callers_outside", {R_GRAPH}, "허용 함수를 허용 밖 호출자가 부름(purge_quarantined·remove_verified_duplicate)"),
    ("l1_alias_module", {R_MOVE}, "별칭: use std::fs as f; f::rename"),
    ("l2_alias_function", {R_MOVE}, "별칭: use std::fs::{rename as mv}; mv(..)"),
    ("l3_glob_import", {R_MOVE}, "글롭: use std::fs::*; copy(..)"),
    ("l4_alias_delete", {R_DELETE}, "별칭: use std::fs::remove_file as rm"),
    ("m_cfg_test_disguise", {R_DELETE}, "src 비시험 파일의 #[cfg(test)] 위장 — 면제 없음"),
    ("n_literal_name", {R_DELETE}, "GetProcAddress 에 넘긴 문자열 리터럴 이름"),
    ("o_second_rename", {R_MOVE}, "safemode/mod.rs 의 두 번째 fs::rename — 허용 1건 초과"),
    ("p_macro_body", {R_DELETE}, "macro_rules! 본문 안의 remove_dir_all"),
    ("q_proof_impl", {R_PROOF}, "증서 타입 impl·튜플 생성"),
    ("r_delete_misc", {R_DELETE}, "나머지 삭제 이름(DELETE_ON_CLOSE·NtDeleteFile·SHFileOperation·IFileOperation·재부팅 삭제)"),
    ("s_replace_outside", {R_MOVE}, "허용 밖 ReplaceFileW(hookcfg/service.rs) + fileio.rs 의 둘째 교체 호출 — 허용 2건 초과"),
    ("t_recycle_outside", {R_DELETE}, "R12-T5 허용 밖 SHEmptyRecycleBinW(storage/exec/regenerable.rs) + recycle.rs 의 셋째 — 허용 2건 초과"),
]
CLEAN_CONTROL = "clean"


def scan_dir(directory):
    return analyze_roots([directory], directory)[0]


def controls():
    """대조군 실행. 반환 0 = 전부 기대대로."""
    base = FIXTURES
    if not base.is_dir():
        print(f"[오류] 대조군 폴더가 없음: {base}", file=sys.stderr)
        return 2
    results = []
    for group, items in (("필수", CORE_CONTROLS), ("보강", EXTRA_CONTROLS)):
        for name, want, label in items:
            d = base / "controls" / name
            if not d.is_dir():
                results.append((group, label, False, [f"고정 입력 폴더 없음: {name}"]))
                continue
            got = {h.rule for h in scan_dir(d)}
            ok = want <= got
            results.append((group, label, ok, [] if ok else [f"기대 {sorted(want)} 실제 {sorted(got)}"]))
    clean = base / CLEAN_CONTROL
    hits = scan_dir(clean) if clean.is_dir() else None
    if hits is None:
        results.append(("양성", "깨끗한 입력 통과", False, ["폴더 없음: clean"]))
    else:
        results.append(("양성", "깨끗한 입력 통과", not hits, [format_hit(h) for h in hits[:3]]))
    print(f"정리 경로 검사기 대조군 ({base.as_posix()}):")
    for group, label, ok, detail in results:
        print(f"  [{'통과' if ok else '실패'}] {group}: {label} {' '.join(detail)}")
    core = [r for r in results if r[0] == "필수"]
    bad = [r for r in results if not r[2]]
    print(f"[{'통과' if not bad else '실패'}] 음성 대조군 필수 {sum(r[2] for r in core)}/{len(core)} · 보강 "
          f"{sum(r[2] for r in results if r[0] == '보강')}/{len(EXTRA_CONTROLS)} · 양성 {sum(r[2] for r in results if r[0] == '양성')}/1")
    return 0 if not bad else 1


def show_allowed():
    print(f"허용 목록 {len(ALLOWED)}곳 + 호출 그래프 {len(CALL_RULES)}개 + 증서 {len(PROOF_FILES)}종:")
    for key, f, mx, why in ALLOWED:
        print(f"  [{key}] {f}  최대 {'제한 없음' if mx is None else str(mx) + '건'} — {why}")
    for name, (callers, definers, reexport) in CALL_RULES.items():
        print(f"  [호출 그래프] {name}: 호출자 {sorted(c.replace(S, '') for c in callers)} / 정의 {sorted(d.replace(S, '') for d in definers)}"
              f" / use 만 {sorted(r.replace(S, '') for r in reexport)}")
    for name, files in PROOF_FILES.items():
        print(f"  [증서] {name}: 생성·impl {sorted(f.replace(S, '') for f in files)}")
    print(f"  [원격 처리기] 경로 {PEER_PATH.pattern} 에서 storage::exec 금지")


def main(argv=None):
    ap = argparse.ArgumentParser(description="정리 경로 검사기 (D-9)")
    ap.add_argument("--root", help="이 폴더 전체를 검색 (기본: 저장소의 crates/, ui/). 허용 목록 경로는 이 폴더 기준")
    ap.add_argument("--controls", action="store_true", help="tools/fixtures/cleanup 의 음성·양성 대조군만 실행")
    ap.add_argument("--show-allowed", action="store_true", help="허용 목록과 사유를 출력하고 끝낸다")
    args = ap.parse_args(argv)

    if args.show_allowed:
        show_allowed()
        return 0
    if args.controls:
        try:
            return controls()
        except (OSError, RuntimeError) as e:
            print(f"[오류] 대조군 실행 실패: {e}", file=sys.stderr)
            return 2

    if args.root:
        base = pathlib.Path(args.root).resolve()
        if not base.is_dir():
            print(f"[오류] 폴더가 없음: {base}", file=sys.stderr)
            return 2
        roots = [base]
    else:
        base = REPO_ROOT
        roots = [REPO_ROOT / r for r in DEFAULT_ROOTS]

    try:
        bad, used, files = analyze_roots(roots, base)
    except (RuntimeError, OSError) as e:
        print(f"[오류] {e}", file=sys.stderr)
        return 2

    scanned = ", ".join(r.relative_to(base).as_posix() if r != base else "." for r in roots)
    print(f"검색 범위: {scanned} / 파일 {files}개 / 패턴 {len(PATTERNS)}종 / 허용 위치 {len(ALLOWED)}곳 / "
          f"호출 그래프 {len(CALL_RULES)}개 · 증서 {len(PROOF_FILES)}종")
    if not args.root:
        pending = []
        for key, f, mx, why in ALLOWED:
            if (key, f) in used:
                continue
            if (REPO_ROOT / f).exists():
                print(f"[경고] 쓰이지 않는 허용 항목: [{key}] {f} ({why})")
            else:
                pending.append(f"[{key}] {f.replace(S, '')}")
        if pending:
            print(f"[정보] 아직 없는 허용 파일 {len(pending)}곳(생기면 그 파일의 사용이 허용 범위 안인지 검사됨): " + ", ".join(pending))
    if bad:
        print(f"[실패] 정리 경로 위반 {len(bad)}건:")
        for h in bad:
            print(format_hit(h))
        return 1
    print("[통과] 허용 위치 밖 삭제·이동·속성 쓰기 0건, 호출 그래프·증서·원격 처리기 위반 0건")
    return 0


if __name__ == "__main__":
    sys.exit(main())
