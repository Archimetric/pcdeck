'use strict';
/* 설정 탭 "일정" 칸 (R7 S4 — 구글 캘린더 비공개 주소, 읽기 전용).
   - 주소는 [저장]을 누르는 순간 입력 칸에서 꺼내 본체로 보내고 곧바로 칸을 비운다. 주소를 변수·저장소·콘솔·DOM 속성에 남기지 않는다.
   - 저장된 주소는 다시 보여 주지 않는다(본체 응답에도 없다) — "저장됨" 만.
   - 상태 줄은 본체가 지금 언어로 만든 문구(status → 옛 status_ko)를 그대로 쓴다. 응답 글자는 textContent 로만 넣는다.
   - [지금 새로 고침]은 누른 뒤 10초 동안 누를 수 없다. 지난번 읽기가 끝나지 않았으면(interrupted) 그 단추를 강조한다. */
(function (global) {
  const PC = global.PC;
  const $ = (id) => document.getElementById(id);
  const REFRESH_LOCK_MS = 10000;
  const t = (key, params) => PC.t('dash.calendar.' + key, params);
  let lockedUntil = 0;
  let last = null;
  let unlockTimer = null;

  function message(e) {
    return PC.t.errorMessage(e);
  }

  function statusClass(state) {
    if (state === 'connected') return 'status applied';
    if (state === 'failed' || state === 'clear_failed' || state === 'unreadable') return 'status failed';
    if (state === 'interrupted' || state === 'checking') return 'status pending';
    return 'status';
  }

  function render(s) {
    last = s;
    const st = $('cal-status');
    st.className = statusClass(s.state);
    st.textContent = t('status', { status: PC.t.pick(s, 'status') });
    $('cal-saved').textContent = t(s.has_address ? 'saved' : 'not_saved');
    const refresh = $('cal-refresh');
    if (s.state === 'interrupted') refresh.classList.add('emph');
    else refresh.classList.remove('emph');
    refresh.disabled = Date.now() < lockedUntil || !s.enabled || !s.has_address;
    $('cal-clear').disabled = !s.has_address && s.state !== 'clear_failed';
  }

  async function refresh() {
    await PC.t.ready().catch(() => {});
    try {
      render(await PC.bridge.call('calendar.status'));
    } catch (e) {
      const st = $('cal-status');
      st.className = 'status failed';
      st.textContent = t('unavailable') + ' — ' + message(e);
    }
  }

  function showResult(kind, text) {
    const el = $('cal-result');
    el.className = 'status ' + kind;
    el.textContent = text;
  }

  /** 입력 칸의 글자를 꺼내고 칸을 비운다 — 꺼낸 글자는 요청 인자로만 쓰고 어디에도 담지 않는다. */
  function takeInput() {
    const el = $('cal-address');
    const v = el.value;
    el.value = '';
    return v;
  }

  async function save() {
    const btn = $('cal-save');
    btn.disabled = true;
    try {
      const r = await PC.bridge.call('calendar.set_address', { address: takeInput() });
      showResult('applied', PC.t.pick(r, 'status'));
    } catch (e) {
      showResult('failed', message(e));
    } finally {
      btn.disabled = false;
      await refresh();
    }
  }

  async function clear() {
    $('cal-address').value = '';
    try {
      await PC.bridge.call('calendar.clear_address');
      showResult('applied', t('cleared'));
    } catch (e) {
      showResult('failed', message(e));
    }
    await refresh();
  }

  async function refreshNow() {
    lockedUntil = Date.now() + REFRESH_LOCK_MS;
    $('cal-refresh').disabled = true;
    clearTimeout(unlockTimer);
    unlockTimer = setTimeout(() => {
      if (last) render(last);
    }, REFRESH_LOCK_MS + 50);
    try {
      await PC.bridge.call('calendar.refresh');
    } catch (e) {
      showResult('failed', message(e));
    }
    await refresh();
  }

  function start() {
    $('cal-save').addEventListener('click', save);
    $('cal-clear').addEventListener('click', clear);
    $('cal-refresh').addEventListener('click', refreshNow);
    // Enter 로도 저장(양식 없이 — CSP form-action 'none')
    PC.t.onChange(() => { if (last) render(last); });
    $('cal-address').addEventListener('keydown', (ev) => {
      if (ev.key === 'Enter') {
        ev.preventDefault();
        save();
      }
    });
  }

  global.PC.calendar = { refresh: refresh, start: start, render: render };
})(window);
