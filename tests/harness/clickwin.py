"""클릭 시험용 tkinter 창: 시험 창(클릭 수신 기록)과 대조군용 투명 창.

시험 창은 일반 z 순서(topmost 아님)로 둔다. 다만 만든 직후 '일반 창들의 맨 위'로 올린다(raise_all - R2-T0: 최대화 브라우저가
시험 창을 가려 0/10 이 나오던 R0 결함의 수정). 실제 사용 환경(브라우저 탭 줄)을 흉내 내려는 것이고,
막대가 항상 위(topmost)라서 막대 쪽 창이 시험 창을 가릴 수 있는 구조를 그대로 시험하기 위해서다.
대조군 투명 창은 topmost + 거의 투명(alpha 0.01) 으로 '보이지 않는데 클릭을 먹는' 사고를 재현한다.
"""

import time
import tkinter as tk

from tests.harness import winmouse


class ClickWindow:
    def __init__(self, win, rect, color, topmost=False, alpha=None):
        self.win, self.rect, self.received = win, rect, []
        win.overrideredirect(True)  # 제목줄 없는 순수 클라이언트 영역 - 좌표가 사각형과 일치
        win.geometry(f"{rect.width}x{rect.height}{rect.left:+d}{rect.top:+d}")
        win.configure(bg=color)
        win.attributes("-topmost", topmost)
        if alpha is not None:
            win.attributes("-alpha", alpha)
        win.bind("<ButtonPress-1>", self._on_click)
        win.update()

    def _on_click(self, event):
        self.received.append((event.x_root, event.y_root))

    def hwnd(self):
        return winmouse.user32.GetAncestor(self.win.winfo_id(), winmouse.GA_ROOT)

    def actual_rect(self):
        return winmouse.window_rect(self.hwnd())


class Scene:
    """시험 창 1개 (+ 대조군이면 투명 창 1개). destroy() 로 정리한다."""

    def __init__(self, test_rect, overlay_rect=None):
        self.root = tk.Tk()
        self.test = ClickWindow(self.root, test_rect, "#cfe8ff")
        self.overlay = None
        if overlay_rect is not None:
            self.overlay = ClickWindow(tk.Toplevel(self.root), overlay_rect, "#000000",
                                       topmost=True, alpha=0.01)
        self.root.lift()
        self.pump(0.3)
        self.raise_all()
        self.pump(0.1)

    def raise_all(self):
        """시험 창을 일반 창들의 맨 위로, 투명 창(있으면)은 항상-위로 다시 올린다. 포커스는 뺏지 않는다."""
        winmouse.raise_window(self.test.hwnd())
        if self.overlay:
            winmouse.raise_window(self.overlay.hwnd(), keep_topmost=True)

    def windows(self):
        return [w for w in (self.test, self.overlay) if w is not None]

    def pump(self, seconds):
        """tk 이벤트를 처리하며 기다린다 (SendInput 이 만든 클릭이 여기서 수신 기록으로 바뀐다)."""
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            self.root.update()
            time.sleep(0.005)

    def destroy(self):
        self.root.destroy()
