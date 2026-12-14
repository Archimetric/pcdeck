'use strict';
/* 설정 — 저장 후 본체가 실제로 적용했다는 확인(ack)을 받기 전에는 "저장됨, 적용 대기" 만 보여 준다 (F-00.12, 03 §5.9 #4).
   5초 안에 ack 가 없으면 "적용되지 않았습니다 — 진단 열기". */
(function (global) {
  const PC = global.PC;
  const F = PC.format;
  const t = (key, params) => PC.t('dash.settings.' + key, params);
  const $ = (id) => document.getElementById(id);
  const ACK_POLL_MS = 400;
  const ACK_TIMEOUT_MS = 5000;
  const KEYS = ['capture_exclude', 'presentation_mode', 'bar_show_disk', 'calendar_google_enabled', 'update_check_enabled', 'settings_drift_watch', 'bar_shape', 'bar_monitor'];
  const saving = new Set();
  // R-047 알약 크기·가로 위치 — 막대를 끌어 바꾸는 값. 이 탭은 지금 값을 보이고 [기본 크기·위치로] 로 되돌린다(세 키를 한 칸에서)
  const SIZE_KEYS = ['bar_width_dip', 'bar_height_dip', 'bar_center_permille'];
  const SIZE_DEFAULTS = { bar_width_dip: '360', bar_height_dip: '28', bar_center_permille: '500' };
  const sizeEntries = {};
  let sizeSaving = false;
  let sizeFailed = false;
  // 5초 안에 ack 가 없었던 키 — 적용될 때까지 이 안내를 유지한다 (주기 갱신이 지우지 않게)
  const failed = new Set();
  let safeActive = false;

  function setStatus(key, kind, text, withDiagLink) {
    const el = $('st-' + key);
    el.className = 'status ' + kind;
    el.textContent = text;
    if (withDiagLink) {
      const b = document.createElement('button');
      b.type = 'button';
      b.className = 'linklike';
      b.textContent = t('diag_open');
      b.addEventListener('click', () => PC.main.show('diagnostics'));
      el.textContent = t('not_applied') + ' — ';
      el.appendChild(b);
    }
  }

  /** "기본값: 켬" 의 값 글자 — 체크 상자(0·1)·발표 모드·막대 모양·모니터. 모르는 값은 값 그대로. */
  function defaultLabel(entry) {
    const v = entry.value;
    if (entry.key === 'presentation_mode') return { off: t('presentation_off'), on: t('presentation_on_short'), auto_apps: t('presentation_auto_short') }[v] || v;
    if (entry.key === 'bar_shape') return v === 'strip' ? t('shape_strip_short') : t('shape_pill');
    if (entry.key === 'bar_monitor') return v === 'primary' ? t('monitor_primary') : v;
    return t(v === '1' ? 'value_on' : v === '0' ? 'value_off' : 'value_off');
  }

  function showEntry(entry) {
    if (entry.state === 'applied') {
      failed.delete(entry.key);
      setStatus(entry.key, 'applied', t('applied', { time: F.clockTime(entry.applied_at_ms) }));
    } else if (entry.state === 'pending' && failed.has(entry.key)) {
      setStatus(entry.key, 'failed', '', true);
    } else if (entry.state === 'pending') {
      setStatus(entry.key, 'pending', t('pending_ack'));
    } else {
      setStatus(entry.key, 'default', t('default_value', { value: defaultLabel(entry) }));
    }
  }

  function applyToInput(entry) {
    if (entry.key === 'bar_shape') {
      // R7 S6: 라디오 둘 (알약/띠) — 저장된 값을 그대로 비춘다(미리 골라 두는 것이 아니다)
      const strip = entry.value === 'strip';
      $('in-bar_shape-pill').checked = !strip;
      $('in-bar_shape-strip').checked = strip;
      return;
    }
    if (entry.key === 'bar_monitor') {
      const changed = savedMonitor !== entry.value;
      savedMonitor = entry.value;
      renderMonitors(changed);
      return;
    }
    const el = $('in-' + entry.key);
    if (!el) return;
    if (el.type === 'checkbox') el.checked = entry.value === '1';
    else el.value = entry.value;
  }

  function sleep(ms) {
    return new Promise((r) => setTimeout(r, ms));
  }

  async function waitApplied(key) {
    const t0 = Date.now();
    while (Date.now() - t0 < ACK_TIMEOUT_MS) {
      await sleep(ACK_POLL_MS);
      const r = await PC.bridge.call('config.get', { keys: [key] });
      const entry = r.entries[0];
      showEntry(entry);
      if (entry.state === 'applied') return true;
    }
    failed.add(key);
    setStatus(key, 'failed', '', true);
    return false;
  }

  async function save(key, value) {
    saving.add(key);
    failed.delete(key);
    setStatus(key, 'pending', PC.t('dash.common.saving'));
    try {
      const r = await PC.bridge.call('config.set', { key: key, value: value });
      showEntry(r.entry);
      if (r.entry.state !== 'applied') await waitApplied(key);
    } catch (e) {
      setStatus(key, 'failed', t('save_failed', { why: PC.t.errorMessage(e) }));
      await load(true);
    } finally {
      saving.delete(key);
      refreshCaptureWarning();
    }
  }

  function listApps(json) {
    try {
      const arr = JSON.parse(json);
      return Array.isArray(arr) && arr.length > 0 ? arr.join(', ') : t('apps_none');
    } catch (_) {
      return t('apps_unreadable');
    }
  }

  // ---- R-047 알약 크기·가로 위치 ----
  function sizeIsDefault() {
    return SIZE_KEYS.every((k) => !sizeEntries[k] || sizeEntries[k].value === SIZE_DEFAULTS[k]);
  }

  /** "폭 360 · 높이 28 · 가로 위치 50%" — 세 값이 다 있을 때만(옛 본체는 키가 없다 → "—", 단추 숨김). */
  function renderSize() {
    const have = SIZE_KEYS.every((k) => sizeEntries[k]);
    $('bar-size-now').textContent = have
      ? t('size_now', {
        w: sizeEntries.bar_width_dip.value,
        h: sizeEntries.bar_height_dip.value,
        pos: String(Math.round(Number(sizeEntries.bar_center_permille.value) / 10)),
      }) + (sizeIsDefault() ? ' · ' + t('size_is_default') : '')
      : '—';
    $('btn-bar-size-reset').hidden = !have;
    $('btn-bar-size-reset').disabled = !have || sizeSaving || sizeIsDefault();
    if (sizeSaving) return;
    const states = SIZE_KEYS.map((k) => sizeEntries[k] && sizeEntries[k].state).filter(Boolean);
    const el = $('st-bar_size');
    if (states.indexOf('pending') >= 0 && sizeFailed) {
      setStatus('bar_size', 'failed', '', true);
    } else if (states.indexOf('pending') >= 0) {
      setStatus('bar_size', 'pending', t('pending_ack'));
    } else if (states.indexOf('applied') >= 0) {
      sizeFailed = false;
      const at = Math.max.apply(null, SIZE_KEYS.map((k) => (sizeEntries[k] && sizeEntries[k].applied_at_ms) || 0));
      setStatus('bar_size', 'applied', t('applied', { time: F.clockTime(at) }));
    } else if (have) {
      setStatus('bar_size', 'default', t('default_value', { value: t('size_default_value') }));
    } else {
      el.className = 'status';
      el.textContent = '';
    }
  }

  /** [기본 크기·위치로]: 기본값과 다른 키만 저장하고, 막대가 다시 배치해 ack 할 때까지 기다린다(5초 넘으면 "적용되지 않았습니다"). */
  async function resetSize() {
    const keys = SIZE_KEYS.filter((k) => sizeEntries[k] && sizeEntries[k].value !== SIZE_DEFAULTS[k]);
    if (keys.length === 0) return;
    sizeSaving = true;
    sizeFailed = false;
    renderSize();
    setStatus('bar_size', 'pending', PC.t('dash.common.saving'));
    try {
      for (const k of keys) {
        const r = await PC.bridge.call('config.set', { key: k, value: SIZE_DEFAULTS[k] });
        sizeEntries[k] = r.entry;
      }
      const t0 = Date.now();
      let done = keys.every((k) => sizeEntries[k].state === 'applied');
      while (!done && Date.now() - t0 < ACK_TIMEOUT_MS) {
        await sleep(ACK_POLL_MS);
        const r = await PC.bridge.call('config.get', { keys: keys });
        r.entries.forEach((e) => { sizeEntries[e.key] = e; });
        done = keys.every((k) => sizeEntries[k].state === 'applied');
      }
      sizeFailed = !done;
    } catch (e) {
      sizeSaving = false;
      renderSize();
      setStatus('bar_size', 'failed', t('save_failed', { why: PC.t.errorMessage(e) }));
      return;
    }
    sizeSaving = false;
    renderSize();
  }

  async function load(force) {
    const r = await PC.bridge.call('config.get');
    r.entries.forEach((entry) => {
      if (entry.key === 'presentation_apps') {
        $('presentation-apps').textContent = t('presentation_apps', { apps: listApps(entry.value) });
      }
      if (SIZE_KEYS.includes(entry.key)) {
        if (!sizeSaving || force) sizeEntries[entry.key] = entry;
        return;
      }
      if (!KEYS.includes(entry.key)) return;
      if (saving.has(entry.key) && !force) return;
      applyToInput(entry);
      if (!saving.has(entry.key)) showEntry(entry);
    });
    renderSize();
  }

  let captureProbe = null;

  // ---- R7 S6 막대를 표시할 모니터 (F-13.1) — 목록은 다리 전용 명령 bar.monitors(dashboard/monitors.rs). 명령이 실패할 때만 주 모니터만 ----
  const MONITOR_PRIMARY = 'primary';
  let savedMonitor = MONITOR_PRIMARY;
  let monitorList = null; // bar.monitors 응답의 monitors (못 읽었으면 null)

  /** `\\.\DISPLAY12` → 12. 모양이 다르면 null. */
  function displayNumber(id) {
    const m = /^\\\\\.\\DISPLAY([1-9][0-9]{0,2})$/.exec(String(id));
    return m ? Number(m[1]) : null;
  }

  function monitorLabel(m) {
    let label = t('monitor_display', { n: m.number || displayNumber(m.id) || '?' }) + ' · ' + m.width + '×' + m.height;
    if (m.primary) label += ' · ' + t('monitor_primary');
    if (m.virtual) label += ' · ' + t('monitor_virtual');
    return label;
  }

  /** 목록 다시 그리기 — "주 모니터" 는 늘 맨 위. 가상 숨기기가 켜져 있어도 지금 고른 모니터는 남긴다. 저장된 모니터가 목록에 없으면
      "디스플레이 N · 연결 안 됨"(목록을 못 읽었으면 그냥 "디스플레이 N"). */
  // 마지막으로 그린 선택지·저장값·안내의 서명 — 같으면 5초 갱신이 칸을 건드리지 않는다(펼쳐 둔 목록이 닫히거나 강조가 되돌아가지 않게)
  let monitorsSig = '';

  /** force = 사용자가 바꾼 것(가상 숨기기·저장값 변경)이라 칸에 있어도 다시 그린다. 주기 갱신(force 아님)은 서명이 같거나
      사용자가 그 칸에 있으면 건너뛴다 — 칸을 떠난 뒤 다음 갱신에서 그린다. 서명에 글자가 들어가므로 언어가 바뀌어도 다시 그린다. */
  function renderMonitors(force) {
    const sel = $('in-bar_monitor');
    if (!sel) return;
    const hideVirtual = $('bar-hide-virtual').checked;
    const items = [[MONITOR_PRIMARY, t('monitor_primary')]];
    let present = savedMonitor === MONITOR_PRIMARY;
    (monitorList || []).forEach((m) => {
      if (m.id === savedMonitor) present = true;
      if (hideVirtual && m.virtual && m.id !== savedMonitor) return;
      items.push([m.id, monitorLabel(m)]);
    });
    if (!present) {
      const n = displayNumber(savedMonitor);
      items.push([savedMonitor, t('monitor_display', { n: n === null ? '?' : n }) + (monitorList ? ' · ' + t('monitor_disconnected') : '')]);
    }
    let note = '';
    if (monitorList === null) note = t('note_list_failed');
    else if (!present) note = t('note_fell_back');
    const sig = JSON.stringify([items, savedMonitor, note]);
    if (force !== true && (sig === monitorsSig || document.activeElement === sel)) return;
    monitorsSig = sig;
    while (sel.firstChild) sel.removeChild(sel.firstChild);
    items.forEach(([value, text]) => {
      const o = document.createElement('option');
      o.value = value;
      o.textContent = text;
      sel.appendChild(o);
    });
    sel.value = savedMonitor;
    $('bar-monitor-note').textContent = note;
  }

  // 본체가 bar.monitors 를 모르면(UNSUPPORTED_TYPE) 이 창이 열려 있는 동안 다시 묻지 않는다(설정 탭은 5초마다 갱신한다)
  let monitorsUnsupported = false;

  async function loadMonitors() {
    if (!monitorsUnsupported) {
      try {
        const r = await PC.bridge.call('bar.monitors');
        monitorList = r && Array.isArray(r.monitors) ? r.monitors : null;
      } catch (e) {
        monitorList = null;
        if (e && e.code === 'UNSUPPORTED_TYPE') monitorsUnsupported = true;
      }
    }
    renderMonitors();
  }

  function refreshCaptureWarning() {
    const wanted = $('in-capture_exclude').checked;
    const bad = wanted && captureProbe !== null && captureProbe.result !== 'ok';
    $('capture-warning').hidden = !bad;
  }

  function renderSafe(rt) {
    const s = rt.safe_mode;
    safeActive = !!(s && s.active);
    let text;
    if (safeActive) {
      text = t('safe_on') + ' — ' + (s.since_ms ? t('safe_since', { time: F.dateTime(s.since_ms) }) : '') +
        (s.expires_at_ms ? ', ' + t('safe_expires', { time: F.dateTime(s.expires_at_ms) }) : '');
    } else if (rt.safe_mode_this_run) {
      text = t('safe_this_run');
    } else {
      text = t('safe_off');
    }
    $('safe-status').textContent = text;
    $('btn-safe-clear').disabled = !safeActive;
  }

  async function loadRuntime() {
    const d = await PC.bridge.call('diagnostics.capabilities');
    captureProbe = d.capabilities.find((c) => c.capability === 'capture_exclude') || null;
    renderSafe(d.runtime);
    refreshCaptureWarning();
  }

  async function refresh() {
    await PC.t.ready().catch(() => {});
    try {
      await load(false);
      await loadMonitors();
      await loadRuntime();
    } catch (e) {
      $('safe-status').textContent = t('read_failed', { why: PC.t.errorMessage(e) });
    }
  }

  async function clearSafeMode() {
    const st = $('st-safe');
    $('btn-safe-clear').disabled = true;
    try {
      const r = await PC.bridge.call('safemode.clear');
      st.className = 'status applied';
      st.textContent = r.was_active ? t('safe_cleared') : t('safe_already_off');
    } catch (e) {
      st.className = 'status failed';
      st.textContent = t('safe_clear_failed', { why: PC.t.errorMessage(e) });
    }
    await refresh();
  }

  function start() {
    $('in-capture_exclude').addEventListener('change', (ev) => save('capture_exclude', ev.target.checked ? '1' : '0'));
    $('in-bar_show_disk').addEventListener('change', (ev) => save('bar_show_disk', ev.target.checked ? '1' : '0'));
    // R7 S4: 구글 캘린더 읽기 켬·끔 — 저장 후 본체(캘린더 작업 스레드)가 반영하고 ack 한다(소비 모듈 calendar_reader)
    $('in-calendar_google_enabled').addEventListener('change', (ev) => save('calendar_google_enabled', ev.target.checked ? '1' : '0'));
    // R6 S6: 업데이트 확인 켬·끔 — 저장 후 본체(업데이트 작업 스레드)가 반영하고 ack 한다(소비 모듈 update). 끄면 요청 0 — 상태 글도 바로 다시 읽는다
    $('in-update_check_enabled').addEventListener('change', (ev) => save('update_check_enabled', ev.target.checked ? '1' : '0').then(() => PC.update.refresh()));
    // R13 T-P: 되돌려진 설정 알림(F-37.2) 켬·끔 — 저장 후 앱의 점검 예약(app::drift)이 반영하고 ack 한다(소비 모듈 winset_engine). 끄면 점검·알림 0
    $('in-settings_drift_watch').addEventListener('change', (ev) => save('settings_drift_watch', ev.target.checked ? '1' : '0'));
    $('in-presentation_mode').addEventListener('change', (ev) => save('presentation_mode', ev.target.value));
    // R7 S6: 막대 모양(알약/띠)·모니터 — 저장 후 막대가 실제로 그 모양·모니터가 된 뒤 ack 한다(아니면 "적용되지 않았습니다")
    ['pill', 'strip'].forEach((v) => {
      $('in-bar_shape-' + v).addEventListener('change', (ev) => { if (ev.target.checked) save('bar_shape', v); });
    });
    $('in-bar_monitor').addEventListener('change', (ev) => {
      savedMonitor = ev.target.value;
      save('bar_monitor', ev.target.value);
    });
    $('bar-hide-virtual').addEventListener('change', () => renderMonitors(true));
    $('btn-safe-clear').addEventListener('click', clearSafeMode);
    // R-047: 막대를 너무 작게·엉뚱한 곳에 두었을 때의 탈출구 — 세 키를 기본값(360×28 DIP, 가운데)으로
    $('btn-bar-size-reset').addEventListener('click', resetSize);
  }

  global.PC.settings = { refresh: refresh, start: start };
})(window);
