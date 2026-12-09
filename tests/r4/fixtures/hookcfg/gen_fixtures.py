"""R4-T3 고정 입력 생성기 - Claude Code 사용자 설정 파일의 **가짜** 사본들 (표준 라이브러리만).

사용자의 실제 ~/.claude 는 읽지도 열지도 않는다. 모든 값은 가짜다:
  - 13 변형(v00~v12): S-9 스파이크(spikes/s9-hooks/merge_roundtrip.py)의 base_settings()/variants() 구조 그대로
    (공식 문서 예시 형태: permissions·env(한글 값)·model·statusLine·기존 훅 3종(미끼 포함)·알 수 없는 미래 키).
    v00 = 스파이크의 "요청서 지정 경로" 사본(v01 과 같은 바이트) - S-9 의 13 행을 그대로 맞추려고 둔다.
  - h7_seven_events: 기존 훅 7종(이벤트 7개)이 있는 설정의 **구조만 본뜬** 가짜. 이벤트 이름·핸들러 모양(command/http,
    matcher, async, shell, timeout)만 흉내 내고 경로·명령은 C:\\fake\\... 같은 가짜 값이다.
  - l01_legacy_and_bait: 이전 위치 pcdeck-hook.exe 항목 + 이름만 비슷한 미끼 + 셸 문자열 미끼.
  - b01~b11: 깨진 입력(끝 쉼표·주석·중복 키·잘림·UTF-16(BOM 있음/없음)·cp949·루트 배열·hooks 배열·이벤트 객체·작은따옴표).

확장자는 .settings - 저장소 인코딩 검사(tools/check_encoding.py)가 .json 의 BOM·비 UTF-8 을 지적하므로, 일부러 그런
바이트를 담은 이 고정 입력은 텍스트 확장자를 쓰지 않는다.

실행: python -I -X utf8 tests/r4/fixtures/hookcfg/gen_fixtures.py   (이 폴더에 덮어씀 - 지우지 않음)
"""

import copy
import json
import pathlib

HERE = pathlib.Path(__file__).resolve().parent


def base_settings():
    return {
        "$schema": "https://json.schemastore.org/claude-code-settings.json",
        "permissions": {"allow": ["Bash(npm run test:*)", "Read(~/.zshrc)"], "deny": ["Bash(curl:*)", "Read(./.env)"]},
        "env": {"DEMO_FLAG": "1", "메모": "한글 값 보존"},
        "model": "example-model",
        "statusLine": {"type": "command", "command": "echo status"},
        "hooks": {
            "PreToolUse": [
                {"matcher": "Bash", "hooks": [{"type": "command", "command": "/path/to/validate-bash.sh", "timeout": 10}]}
            ],
            "Notification": [
                {"hooks": [{"type": "command", "command": "echo pcdeck-hook", "async": True}]}
            ],
            "Stop": [
                {"hooks": [{"type": "http", "url": "http://localhost:8080/hooks/stop", "timeout": 30}]}
            ],
        },
        "unknownFutureKey": {"nested": [1, 2, {"a": None}], "flag": True},
    }


def j(obj, indent=2, nl="\n", final=True, bom=False, **kw):
    s = json.dumps(obj, indent=indent, **kw) if indent is not None else json.dumps(obj, separators=(",", ":"), **kw)
    if final:
        s += "\n"
    s = s.replace("\n", nl)
    raw = s.encode("utf-8")
    return b"\xef\xbb\xbf" + raw if bom else raw


def variants():
    b = base_settings()
    out = {}
    out["v01_canonical_lf_2sp"] = j(b, ensure_ascii=False)
    out["v00_main_requested_path"] = out["v01_canonical_lf_2sp"]
    out["v02_crlf"] = j(b, ensure_ascii=False, nl="\r\n")
    out["v03_indent4"] = j(b, ensure_ascii=False, indent=4)
    out["v04_tab_indent"] = j(b, ensure_ascii=False, indent="\t")
    out["v05_compact_one_line"] = j(b, ensure_ascii=False, indent=None, final=False)
    out["v06_utf8_bom"] = j(b, ensure_ascii=False, bom=True)
    out["v07_u_escapes"] = j(b, ensure_ascii=True)
    out["v08_no_final_newline"] = j(b, ensure_ascii=False, final=False)
    nohooks = copy.deepcopy(b)
    del nohooks["hooks"]
    out["v09_no_hooks_key"] = j(nohooks, ensure_ascii=False)
    out["v10_empty_object"] = b"{}\n"
    out["v11_only_permissions"] = j({"permissions": {"allow": ["Read"]}}, ensure_ascii=False)
    out["v12_noncanonical_numbers"] = j(b, ensure_ascii=False).replace(
        b'"example-model"', b'"example-model",\n  "cleanupPeriodDays": 3e1,\n  "ratio": 0.50'
    )
    return out


def seven_events():
    """기존 훅 7종 - 구조만 본뜬 가짜. 이벤트 7개, 핸들러 모양 다양."""
    ps = "C:\\fake\\hq\\hooks\\"
    return {
        "$schema": "https://json.schemastore.org/claude-code-settings.json",
        "env": {"FAKE_ONLY": "0"},
        "permissions": {"allow": ["Bash(git status)"], "defaultMode": "default"},
        "hooks": {
            "SessionStart": [{"hooks": [{"type": "command", "command": "powershell -NoProfile -File " + ps + "banner.ps1", "timeout": 15}]}],
            "UserPromptSubmit": [{"hooks": [{"type": "command", "command": "python " + ps + "route.py", "timeout": 20}]}],
            "PreToolUse": [
                {"matcher": "Bash", "hooks": [{"type": "command", "command": "python " + ps + "guard_bash.py", "timeout": 10}]},
                {"matcher": "Edit|Write", "hooks": [{"type": "command", "command": "python " + ps + "guard_edit.py"}]},
            ],
            "PostToolUse": [{"matcher": "Write", "hooks": [{"type": "command", "command": "python " + ps + "after_write.py", "async": True}]}],
            "Notification": [{"hooks": [{"type": "command", "command": "echo pcdeck-hook", "shell": "powershell"}]}],
            "Stop": [{"hooks": [{"type": "command", "command": "python " + ps + "stop_log.py"}]}],
            "SubagentStop": [{"hooks": [{"type": "http", "url": "http://127.0.0.1:9/fake", "timeout": 5}]}],
        },
        "statusLine": {"type": "command", "command": "python " + ps + "status.py"},
        "includeCoAuthoredBy": False,
    }


def legacy_and_bait():
    return {
        "hooks": {
            "Stop": [
                {"hooks": [{"type": "command", "command": "C:\\old-install\\pcdeck\\pcdeck-hook.exe", "args": ["--event", "Stop"]}]},
                {"hooks": [{"type": "command", "command": "echo pcdeck-hook"}]},
            ],
            "SessionEnd": [
                {"hooks": [
                    {"type": "command", "command": "\"C:\\fake\\pcdeck-hook.exe\" --event SessionEnd"},
                    {"type": "command", "command": "C:\\old-install\\pcdeck\\pcdeck-hook.exe", "args": ["--event", "SessionEnd"]},
                ]},
            ],
        },
        "disableAllHooks": True,
    }


def broken():
    good = j({"a": 1, "hooks": {}}, ensure_ascii=False).decode("utf-8")
    return {
        "b01_trailing_comma": b'{\n  "a": 1,\n  "hooks": {},\n}\n',
        "b02_comment": b'{\n  // comment\n  "a": 1\n}\n',
        "b03_duplicate_key": b'{\n  "hooks": {},\n  "hooks": {"Stop": []}\n}\n',
        "b04_truncated": good.encode("utf-8")[:-4],
        "b05_utf16le_bom": b"\xff\xfe" + good.encode("utf-16-le"),
        "b06_cp949": '{\n  "env": {"메모": "한글"}\n}\n'.encode("cp949"),
        "b07_root_array": b"[1, 2]\n",
        "b08_hooks_array": b'{\n  "hooks": []\n}\n',
        "b09_event_object": b'{\n  "hooks": {\n    "Stop": {"hooks": []}\n  }\n}\n',
        "b10_utf16le_nobom": good.encode("utf-16-le"),
        "b11_single_quotes": b"{'a': 1}\n",
    }


def main():
    files = {}
    files.update(variants())
    files["h7_seven_events"] = j(seven_events(), ensure_ascii=False)
    files["l01_legacy_and_bait"] = j(legacy_and_bait(), ensure_ascii=False)
    files.update(broken())
    for name, raw in sorted(files.items()):
        (HERE / (name + ".settings")).write_bytes(raw)
    print("wrote %d fixtures to %s" % (len(files), HERE.name))


main()
