"""시험 제어 파일(control/command.txt) 쓰기 - 명령 사이 간격을 하네스가 지킨다 (R2-T0, R1 관찰 6).

앱의 시험 모드(--test-harness)는 command.txt 를 **500 ms 틱마다 한 번** 읽는다. 한 틱 안에 파일을 두 번 쓰면 앞의 명령은
읽히기 전에 덮여 사라진다 (오류도 로그도 없다). 그래서 쓰는 쪽(여기)이 직전 쓰기와 MIN_COMMAND_GAP_S 이상 띄운다.
앱 쪽을 고치지 않는다 - 제어 파일은 시험 전용이고 제품 동작이 아니다.

  writer = CommandWriter(home)
  writer.send("dashboard open home")   # 직전 명령과 0.7 초 미만이면 남은 시간만큼 먼저 기다린다
"""

import os
import pathlib
import time

APP_TICK_S = 0.5                       # 앱이 command.txt 를 읽는 주기 (harness.rs 머리말)
MIN_COMMAND_GAP_S = APP_TICK_S + 0.2   # 한 틱 + 여유: 이 간격이면 항상 서로 다른 틱에 읽힌다


class CommandPacer:
    """직전 쓰기 시각을 기억해 다음 쓰기까지 필요한 대기만 한다. clock/sleep 주입으로 시간 없이 시험한다."""

    def __init__(self, gap=MIN_COMMAND_GAP_S, clock=time.monotonic, sleep=time.sleep):
        self.gap, self.clock, self.sleep = gap, clock, sleep
        self.last = None

    def wait(self):
        """필요하면 기다리고, 기다린 초를 돌려준다."""
        if self.last is None:
            return 0.0
        remaining = self.gap - (self.clock() - self.last)
        if remaining > 0:
            self.sleep(remaining)
            return remaining
        return 0.0

    def mark(self):
        self.last = self.clock()


def write_command_file(home, text):
    """control/command.txt 를 원자적으로(임시 파일 -> 교체) 쓴다 - 앱이 쓰다 만 파일을 읽지 않게."""
    ctrl = pathlib.Path(home) / "control"
    ctrl.mkdir(exist_ok=True)
    tmp = ctrl / "command.txt.tmp"
    tmp.write_text(text + "\n", encoding="utf-8")
    os.replace(tmp, ctrl / "command.txt")


class CommandWriter:
    def __init__(self, home, pacer=None, write=write_command_file, sleep=time.sleep):
        self.home, self.pacer, self._write, self._sleep = home, pacer or CommandPacer(), write, sleep

    def send(self, text, settle=0.8):
        """한 줄 명령. 직전 명령과의 간격을 지킨 뒤 쓰고, settle 초 기다린다(앱이 처리할 시간)."""
        self.pacer.wait()
        self._write(self.home, text)
        self.pacer.mark()
        self._sleep(settle)
