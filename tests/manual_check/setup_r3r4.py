"""R3-T8·R4-T6 개발자 클릭 확인용 시험 환경 — 가짜 데이터로 시험 모드 pcdeck 를 띄운다(운영 데이터·실제 ~/.claude 무접촉).

만드는 것(모두 %TEMP%\\pcdeck-tomcheck-<시각>\\ 아래, 확인이 끝나면 `--cleanup <폴더>` 로 정리):
- tree\\profile\\AppData\\Local\\{Temp, npm-cache, Google\\Chrome\\User Data\\Default\\Cache}: 오래된(40일) 재생성물
- tree\\profile\\프로젝트\\{package.json, node_modules}: 개발 빌드 산출물(격리 이동 제안)
- tree\\profile\\작업폴더\\.git + 문서: 작업 폴더
- tree\\profile\\동영상\\큰파일.bin: 1.2 GiB 미리 할당 아님 — 희소가 아닌 실제 파일은 디스크를 쓰므로 300 MiB 로 줄이고 "큰 파일" 대신 보통 파일
- claude\\sessions\\<pid>.json 2개(작업 중·유휴) — 칩 "Claude 2"
- claude\\settings.json: 기존 훅 7종 구조의 가짜 설정(tests/r4/fixtures/hookcfg/h7_seven_events.settings)

실행: python -I -X utf8 tests/manual_check/setup_r3r4.py            → pcdeck 를 띄우고 경로·안내를 출력(앱은 계속 떠 있음)
      python -I -X utf8 tests/manual_check/setup_r3r4.py --cleanup <폴더>  → 그 폴더만 정리(pcdeck 가 꺼진 뒤)
"""

import hashlib
import json
import os
import pathlib
import shutil
import subprocess
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
TEMP = pathlib.Path(os.environ["TEMP"])


def write(p, nbytes, old_days=None):
    p.parent.mkdir(parents=True, exist_ok=True)
    chunk = hashlib.sha256(str(p).encode("utf-8")).digest() * 2048
    with open(p, "wb") as f:
        left = nbytes
        while left > 0:
            n = min(left, len(chunk))
            f.write(chunk[:n])
            left -= n
    if old_days:
        t = time.time() - old_days * 86400
        os.utime(p, (t, t))


def age_dir(d, days):
    t = time.time() - days * 86400
    for root, dirs, files in os.walk(d):
        for n in files + dirs:
            os.utime(os.path.join(root, n), (t, t))
    os.utime(d, (t, t))


def setup():
    free = shutil.disk_usage("C:\\").free / 2**30
    if free < 20:
        sys.exit("C: 여유 %.1f GiB < 20 GiB — 시작하지 않음" % free)
    base = TEMP / ("pcdeck-tomcheck-" + time.strftime("%Y%m%d-%H%M%S"))
    tree, home, claude = base / "tree", base / "home", base / "claude"
    prof = tree / "profile"
    local = prof / "AppData" / "Local"
    (tree / "system").mkdir(parents=True)
    for i in range(30):
        write(local / "Temp" / ("old-%02d.tmp" % i), 2 * 2**20, old_days=40)
    for i in range(20):
        write(local / "npm-cache" / "_cacache" / "content-v2" / ("f%02d" % i), 3 * 2**20, old_days=40)
    for i in range(15):
        write(local / "Google" / "Chrome" / "User Data" / "Default" / "Cache" / "Cache_Data" / ("f_%02d" % i), 2 * 2**20, old_days=40)
    proj = prof / "프로젝트"
    (proj / "package.json").parent.mkdir(parents=True, exist_ok=True)
    (proj / "package.json").write_text("{}", encoding="utf-8")
    for i in range(40):
        write(proj / "node_modules" / ("pkg%02d" % i) / "index.js", 1 * 2**20)
    age_dir(proj / "node_modules", 90)
    work = prof / "작업폴더"
    (work / ".git").mkdir(parents=True)
    (work / ".git" / "HEAD").write_text("ref: refs/heads/main\n", encoding="utf-8")
    write(work / "문서" / "메모.txt", 64 * 1024)
    write(prof / "동영상" / "촬영본.bin", 300 * 2**20, old_days=120)

    sessions = claude / "sessions"
    sessions.mkdir(parents=True)
    shutil.copyfile(REPO / "tests" / "r4" / "fixtures" / "hookcfg" / "h7_seven_events.settings", claude / "settings.json")
    home.mkdir(parents=True)

    exe = REPO / "target" / "release" / "pcdeck.exe"
    env = dict(os.environ, PCDECK_HOME=str(home))
    env.pop("CLAUDE_CONFIG_DIR", None)
    args = [str(exe), "--test-mode", "--no-hotkeys", "--storage-test-tree=" + str(tree), "--claude-home=" + str(claude)]
    proc = subprocess.Popen(args, env=env, cwd=str(home), creationflags=0x00000008)  # DETACHED_PROCESS
    # 가짜 세션 2개 — 살아 있는 pid 가 필요해 pcdeck 자신과 explorer.exe 의 pid 를 빌린다(세션 파일은 가짜 홈 안)
    out = subprocess.run(["tasklist", "/FI", "IMAGENAME eq explorer.exe", "/FO", "CSV", "/NH"], capture_output=True, encoding="utf-8", errors="replace").stdout
    explorer = int(out.split(",")[1].strip('"')) if out.count(",") >= 1 else proc.pid
    now = int(time.time() * 1000)
    for pid, sid, status in ((proc.pid, "dev-check-a", "busy"), (explorer, "dev-check-b", "idle")):
        (sessions / ("%d.json" % pid)).write_text(json.dumps({"pid": pid, "sessionId": sid, "cwd": "C:\\fake\\work\\" + sid,
                                                               "status": status, "statusUpdatedAt": now}), encoding="utf-8")
    print("pcdeck 시험 모드 시작 pid=%d" % proc.pid)
    print("시험 폴더: %s" % base)


def cleanup(folder):
    p = pathlib.Path(folder).resolve()
    if not (str(p).lower().startswith(str(TEMP).lower()) and p.name.startswith("pcdeck-tomcheck-")):
        sys.exit("정리 거부: %TEMP%\\pcdeck-tomcheck-* 만")
    shutil.rmtree(p)
    print("정리함: %s" % p.name)


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "--cleanup":
        cleanup(sys.argv[2])
    else:
        setup()
