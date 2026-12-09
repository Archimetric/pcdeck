"""대상 프로세스 트리 추적 (순수 로직 - Win32 호출은 주입받는다).

대상 = PID 하나 또는 실행 파일 이름 -> 그 프로세스 + 자식 + 손자 ... 전부.

함정 두 가지를 막는다.
  1. PID 재사용: 부모가 죽고 같은 PID 를 다른 프로세스가 받으면 th32ParentProcessID 가
     엉뚱한 프로세스를 가리킨다. 자식의 생성 시각이 부모보다 이르면 부모 관계를 버린다.
  2. 고아: 루트가 먼저 죽어도(WebView2 자식이 남는 경우) 한 번 트리에 들어온 프로세스는
     같은 PID·같은 생성 시각이면 계속 포함한다.
"""

from collections import defaultdict


def _norm_exe(name):
    name = name.lower()
    return name if name.endswith(".exe") else name + ".exe"


class TreeTracker:
    def __init__(self, pid=None, exe_name=None, exclude_pids=()):
        if (pid is None) == (exe_name is None):
            raise ValueError("pid 와 exe_name 중 정확히 하나만 지정")
        self.pid = pid
        self.exe_name = _norm_exe(exe_name) if exe_name else None
        self.exclude = set(exclude_pids)
        self.known = {}  # pid -> 생성 시각(None = 확인 불가)
        self._root_seen, self._root_ct = False, None

    def update(self, procs, ctime):
        """procs: [ProcInfo], ctime(pid)->정수|None. 반환: 현재 트리의 ProcInfo 리스트."""
        by_pid = {p.pid: p for p in procs}
        cache = {}

        def created(pid):
            if pid not in cache:
                cache[pid] = ctime(pid)
            return cache[pid]

        children = defaultdict(list)
        for p in procs:
            if p.pid != p.ppid:
                children[p.ppid].append(p.pid)

        frontier = []
        if self.pid is not None and self.pid in by_pid:
            if not self._root_seen:
                self._root_seen, self._root_ct = True, created(self.pid)
            if created(self.pid) == self._root_ct:  # 같은 PID 를 다른 프로세스가 받았으면 제외
                frontier.append(self.pid)
        if self.exe_name:
            frontier += [p.pid for p in procs if p.exe.lower() == self.exe_name]
        for pid, ct in self.known.items():  # 고아가 된 이전 구성원
            if pid in by_pid and (ct is None or created(pid) == ct):
                frontier.append(pid)

        members, queue = {}, [p for p in frontier if p not in self.exclude]
        while queue:
            pid = queue.pop()
            if pid in members or pid == 0:
                continue
            members[pid] = created(pid)
            for child in children.get(pid, ()):
                cp, ch = members[pid], created(child)
                if child in self.exclude or (cp is not None and ch is not None and ch < cp):
                    continue  # PID 재사용으로 부모 관계가 거짓
                queue.append(child)
        self.known = members
        return [by_pid[pid] for pid in sorted(members)]
