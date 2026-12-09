'use strict';
/* 홈 — 커밋 차지·디스크·상위 5 프로그램. 값은 모두 IF-09 (overview.get / processes.top / diagnostics.capabilities). */
(function (global) {
  const PC = global.PC;
  const F = PC.format;
  const $ = (id) => document.getElementById(id);
  const MARKS = { normal: '●', caution: '▲', danger: '■', unknown: '?' };
  let safeThisRun = false;
  let lastOverview = null;
  let lastTop = null;

  const t = (key, params) => PC.t(key, params);

  /** 상태 배지 글자 — 표시(● ▲ ■ ?)는 data-mark, 글자는 문구 표(native.level.*). 본체가 준 level_ko 는 쓰지 않는다(언어가 바뀌어도 맞게). */
  function setLevel(level) {
    const known = MARKS[level] ? level : 'unknown';
    const cls = 'level-' + known;
    const badge = $('commit-level');
    badge.className = 'badge ' + cls;
    badge.textContent = t('native.level.' + known);
    badge.setAttribute('data-mark', MARKS[level] || MARKS.unknown);
    $('commit-gauge').className = 'gauge ' + cls;
  }

  function renderOverview(o) {
    lastOverview = o;
    const pct = F.percent(o.commit_ratio);
    if (o.commit_limit_bytes > 0 && pct !== null) {
      $('commit-line').textContent = F.fmtGb(o.commit_used_bytes) + ' / ' + F.fmtGb(o.commit_limit_bytes) + ' GB';
      $('commit-pct').textContent = pct + '%';
      $('commit-gauge-fill').style.width = Math.min(100, pct) + '%';
      $('commit-gauge').setAttribute('aria-valuenow', String(Math.min(100, pct)));
    } else {
      $('commit-line').textContent = t('dash.home.unreadable');
      $('commit-pct').textContent = '—';
      $('commit-gauge-fill').style.width = '0';
      $('commit-gauge').setAttribute('aria-valuenow', '0');
    }
    setLevel(o.level);
    $('avail-min').textContent = o.avail_phys_min_5min_bytes === null
      ? t('native.mem.avail_min_none')
      : t('native.mem.avail_min', { gb: F.fmtGb(o.avail_phys_min_5min_bytes) });
    if (o.disk_free_bytes === null) {
      $('disk-line').textContent = t('dash.home.unreadable');
    } else {
      $('disk-line').textContent = o.disk_total_bytes === null
        ? t('dash.home.disk_free', { free: F.fmtGb(o.disk_free_bytes) })
        : t('dash.home.disk_free_total', { free: F.fmtGb(o.disk_free_bytes), total: F.fmtGb(o.disk_total_bytes) });
    }
    $('home-stamp').textContent = o.open_alert_count > 0
      ? t('dash.home.stamp_alerts', { time: F.clockTime(Date.now()), n: o.open_alert_count })
      : t('dash.home.stamp', { time: F.clockTime(Date.now()) });
  }

  function renderNoOverview(err) {
    lastOverview = null;
    $('commit-line').textContent = safeThisRun ? t('dash.home.safe_title') : (err && err.code === 'BUSY' ? t('dash.home.top_measuring') : t('dash.home.unreadable'));
    $('commit-pct').textContent = '—';
    $('commit-gauge-fill').style.width = '0';
    setLevel('unknown');
    $('avail-min').textContent = t('dash.home.avail_min_blank');
    $('disk-line').textContent = '—';
    $('home-stamp').textContent = safeThisRun ? t('dash.home.safe_no_measure') : (err ? PC.t.errorMessage(err) : '');
  }

  function cell(tag, text, cls) {
    const c = document.createElement(tag);
    c.textContent = text;
    if (cls) c.className = cls;
    return c;
  }

  function renderProcesses(p, presentation) {
    const body = $('top-body');
    body.textContent = '';
    if (!p || p.groups.length === 0) {
      const tr = document.createElement('tr');
      const td = cell('td', safeThisRun ? t('dash.home.safe_no_measure') : t('dash.home.top_none'), 'muted');
      td.colSpan = 3;
      tr.appendChild(td);
      body.appendChild(tr);
    } else {
      p.groups.forEach((g) => {
        const tr = document.createElement('tr');
        tr.appendChild(cell('th', PC.names.readableName(g.exe_name)));
        tr.firstChild.setAttribute('scope', 'row');
        tr.appendChild(cell('td', t('dash.home.count', { n: g.process_count }), 'num'));
        tr.appendChild(cell('td', g.commit_bytes === null ? '—' : F.fmtGb(g.commit_bytes) + ' GB', 'num'));
        body.appendChild(tr);
      });
    }
    $('top-unreadable').textContent = t('native.programs.unreadable', { n: p ? p.unreadable_count : '—' });
    let age = p && p.ts_ms ? t('dash.home.top_age', { ago: F.secondsAgo(p.ts_ms, Date.now()) }) : '';
    if (presentation) age = (age ? age + ' ' : '') + t('dash.home.top_masked');
    $('top-age').textContent = age;
    lastTop = { p: p, presentation: presentation };
  }

  async function refresh() {
    await PC.t.ready().catch(() => {});
    const [ov, pr, dg] = await Promise.allSettled([
      PC.bridge.call('overview.get'),
      PC.bridge.call('processes.top', { n: 5 }),
      PC.bridge.call('diagnostics.capabilities'),
    ]);
    let presentation = false;
    if (dg.status === 'fulfilled') {
      safeThisRun = !!dg.value.runtime.safe_mode_this_run;
      presentation = !!dg.value.runtime.presentation_active;
    }
    $('safe-note').hidden = !safeThisRun;
    if (ov.status === 'fulfilled') renderOverview(ov.value);
    else renderNoOverview(ov.reason);
    renderProcesses(pr.status === 'fulfilled' ? pr.value : null, presentation);
  }

  /** 언어가 바뀌면 지금 값으로 다시 그린다(글자 틀만 새 언어 — 값은 그대로). */
  function repaint() {
    if (lastOverview) renderOverview(lastOverview);
    if (lastTop) renderProcesses(lastTop.p, lastTop.presentation);
  }

  function start() {
    PC.t.onChange(repaint);
    PC.bridge.on('overview', (o) => {
      if (!safeThisRun) renderOverview(o);
    });
    PC.bridge.call('overview.subscribe').catch(() => {});
  }

  // safe = 마지막 diagnostics.capabilities 의 runtime.safe_mode_this_run — 홈의 Claude 세션 묶음 카드(R-042)가 명령을 새로 늘리지 않고 이 값을 같이 쓴다
  global.PC.home = { refresh: refresh, start: start, last: () => lastOverview, safe: () => safeThisRun };
})(window);
