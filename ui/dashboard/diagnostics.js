'use strict';
/* 진단 — pcdeck 자신의 메모리(상한 대비), 측정 능력, 안전 모드, 수집기 통계. 값은 diagnostics.capabilities 하나로 받는다. */
(function (global) {
  const PC = global.PC;
  const F = PC.format;
  const $ = (id) => document.getElementById(id);

  const t = (key, params) => PC.t('dash.diag.' + key, params);
  /** 측정 능력 이름·결과 글자 — 키는 본체가 주는 capability·result 이름 그대로(모르는 이름은 이름 그대로 보인다). */
  const CAPS = ['pdh_page_input', 'pdh_disk_queue', 'pdh_gpu_util', 'pdh_net_recv', 'pdh_net_sent', 'capture_exclude'];
  const RESULTS = ['ok', 'unavailable', 'error'];
  let last = null;

  function renderSelf(d) {
    const s = d.self_sample;
    const limitMib = d.self_memory_limit_mib;
    const limitText = t('limit', { gb: (limitMib / 1024).toFixed(1), mib: limitMib });
    if (!s) {
      $('self-line').textContent = t('self_none', { limit: limitText });
      $('self-warn').hidden = true;
      $('self-detail').textContent = t('self_hint');
      return;
    }
    // 상한과 비교하는 값은 Private 작업 집합(F-00.9). 못 읽었으면 개인 바이트 합.
    const used = s.private_working_set_bytes === null ? s.total_private_bytes : s.private_working_set_bytes;
    $('self-line').textContent =
      F.fmtGbFine(used, 3) + ' GB (' + F.fmtMib(used) + ' MiB) / ' + limitText;
    const over = used > limitMib * F.MIB;
    const warn = $('self-warn');
    warn.hidden = !over;
    if (over) {
      warn.textContent = s.dashboard_open ? t('over_dashboard') : t('over_self');
    }
    const parts = [
      t('recorded_ago', { ago: F.secondsAgo(s.ts_ms, Date.now()) }),
      t('breakdown', { core: F.fmtMib(s.core_private_bytes), child: F.fmtMib(s.child_private_bytes) }),
      t(s.dashboard_open ? 'dashboard_open' : 'dashboard_closed'),
    ];
    $('self-detail').textContent = parts.join(' · ');
  }

  function renderCaps(items) {
    const body = $('caps-body');
    body.textContent = '';
    items.forEach((c) => {
      const tr = document.createElement('tr');
      const name = document.createElement('th');
      name.scope = 'row';
      name.textContent = CAPS.indexOf(c.capability) >= 0 ? t('cap.' + c.capability) : c.capability;
      const st = document.createElement('td');
      st.textContent = (RESULTS.indexOf(c.result) >= 0 ? t('result.' + c.result) : c.result) + (c.code !== null && c.result !== 'ok' ? ' (' + t('error_code', { code: c.code }) + ')' : '');
      tr.appendChild(name);
      tr.appendChild(st);
      body.appendChild(tr);
    });
    const bad = items.filter((c) => c.result !== 'ok').length;
    $('caps-summary').textContent = items.length === 0
      ? t('caps_none')
      : (bad === 0 ? t('caps_all_ok') : t('caps_some_bad', { n: bad }));
  }

  function renderSafe(rt) {
    const s = rt.safe_mode;
    let text = rt.safe_mode_this_run ? t('safe_this_run') + ' ' : '';
    if (s && s.active) {
      text += t('safe_on', { since: s.since_ms ? F.dateTime(s.since_ms) : '—', expires: s.expires_at_ms ? F.dateTime(s.expires_at_ms) : '—' });
    } else if (s) {
      text += t('safe_off', { n: s.crashes_recorded });
    } else {
      text += t('safe_unread');
    }
    $('diag-safe').textContent = text;
  }

  function renderCollector(c) {
    const dl = $('coll-stats');
    dl.textContent = '';
    const rows = c === null
      ? [[t('coll_name'), t('coll_none')]]
      : [
        [t('coll_ticks'), String(c.ticks)],
        [t('coll_samples'), t('coll_samples_value', { n: c.samples_written, rows: c.process_rows_written })],
        [t('coll_self_samples'), t('times', { n: c.self_samples_written })],
        [t('coll_cap_events'), t('times', { n: c.capability_events_written })],
        [t('coll_read_failures'), t('times', { n: c.read_failures })],
        [t('coll_write_failures'), t('times', { n: c.write_failures })],
        [t('coll_last_tick'), (c.last_tick_micros / 1000).toFixed(1) + ' ms'],
        [t('coll_last_sample'), (c.last_sample_micros / 1000).toFixed(1) + ' ms'],
      ];
    rows.forEach((r) => {
      const dt = document.createElement('dt');
      dt.textContent = r[0];
      const dd = document.createElement('dd');
      dd.textContent = r[1];
      dl.appendChild(dt);
      dl.appendChild(dd);
    });
  }

  function paint(d) {
    renderSelf(d);
    renderCaps(d.capabilities);
    renderSafe(d.runtime);
    renderCollector(d.runtime.collector);
  }

  async function refresh() {
    await PC.t.ready().catch(() => {});
    try {
      const d = await PC.bridge.call('diagnostics.capabilities');
      last = d;
      paint(d);
    } catch (e) {
      $('self-line').textContent = t('read_failed', { why: PC.t.errorMessage(e) });
    }
  }

  // 언어가 바뀌면 받아 둔 값으로 글자만 다시 그린다(5초 갱신을 기다리지 않는다)
  PC.t.onChange(() => { if (last) paint(last); });

  global.PC.diagnostics = { refresh: refresh };
})(window);
