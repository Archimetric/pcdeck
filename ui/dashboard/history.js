'use strict';
/* 나의 기록 (R7 S7 — F-11.1 추이 그래프 · F-11.2 CSV 내보내기, 문구 원본 = 03 [R7 S7]). 홈 탭 "나의 기록" 카드 하나.
   - 값은 IF-09 history.series 한 번에 항목 넷(기간마다) — 항목 단추는 받은 값에서 바꿔 그리기만 한다.
   - 홈 탭이 보일 때만 읽는다(탭 단추·navigate 푸시·60초). 다른 탭을 연 시험·사용자에게 작업 스레드 몫을 더하지 않는다.
   - 그래프는 인라인 SVG 를 DOM API 로 만든다(마크업 문자열 없음). SVG 이름공간은 정적 HTML 의 <svg> 요소에서 읽는다.
   - 표본이 없는 칸은 점이 없다 — 칸이 이어지지 않으면 선을 끊는다(값을 지어내지 않는다).
   - 색만으로 말하지 않는다: 모드 구간은 아래 목록, 끊김 표시는 건수 글자, 점마다 <title>(시각·평균·최저·최고). */
(function (global) {
  const PC = global.PC;
  const F = PC.format;
  const h = PC.dom.h;
  const fill = PC.dom.fill;
  const $ = (id) => document.getElementById(id);

  // 키(기간·항목) 목록 — 글자는 문구 표(dash.history.*)에서 지금 언어로 찾는다
  const RANGES = ['24h', '7d', '30d'];
  const METRICS = ['commit', 'disk_free', 'cpu'];
  const T = (key, params) => PC.t('dash.history.' + key, params);
  const metricLabel = (m) => T('metric_' + (m === 'disk_free' ? 'disk' : m));
  const rangeLabel = (r) => T('range_' + r);
  const AXIS_KEY = { commit: 'axis_commit', disk_free: 'axis_disk_free', cpu: 'axis_cpu' };
  const REFRESH_MS = 60000;
  const EXPORT_TIMEOUT_MS = 30 * 60 * 1000; // 사용자가 저장 대화상자에서 고르는 시간
  const PAD = { l: 46, r: 10, t: 10, b: 24 };
  const HEIGHT = 200;

  // drawnWidth = 마지막으로 그릴 때 잰 그래프 너비(px, 숨어 있었으면 0)
  const state = { range: '24h', metric: 'commit', data: null, loading: false, exporting: false, seq: 0, animate: true, drawnWidth: 0 };

  function svgEl(tag, attrs, text) {
    const root = $('hist-svg');
    const el = document.createElementNS(root.namespaceURI, tag);
    Object.keys(attrs || {}).forEach((k) => el.setAttribute(k, String(attrs[k])));
    if (text !== undefined) el.textContent = text;
    return el;
  }

  function two(n) {
    return String(n).padStart(2, '0');
  }

  /** 시각 글자(현지): 24시간 = HH:MM, 그 밖 = M/D HH:MM. */
  function when(ms, range) {
    const d = new Date(ms);
    const hm = two(d.getHours()) + ':' + two(d.getMinutes());
    return range === '24h' ? hm : (d.getMonth() + 1) + '/' + d.getDate() + ' ' + hm;
  }

  /** 항목 값 → 화면 글자. */
  function fmtValue(metric, v) {
    if (typeof v !== 'number' || !isFinite(v)) return '—';
    if (metric === 'commit') return Math.round(v * 100) + '%';
    if (metric === 'cpu') return Math.round(v) + '%';
    return F.fmtGb(v) + ' GB';
  }

  /** 세로축 위쪽 끝(값 단위). */
  function yMax(metric, data, points) {
    if (metric === 'commit') return 1;
    if (metric === 'cpu') return 100;
    const top = points.reduce((m, p) => Math.max(m, p.max), 0);
    return Math.max(data.disk_total_bytes || 0, top) || 1;
  }

  /** 눈금(현지 시각 경계 — 일광 절약 시간에도 맞게 Date 로 하나씩 만든다). 24시간 = 3시간마다 정시, 7일 = 매일 0시, 30일 = 5일마다 0시. */
  function ticks(from, to, range) {
    const out = [];
    const d = new Date(from);
    if (range === '24h') {
      d.setMinutes(0, 0, 0);
      while (d.getTime() < from || d.getHours() % 3 !== 0) d.setHours(d.getHours() + 1);
      for (let i = 0; i < 12 && d.getTime() < to; i++) {
        out.push({ t: d.getTime(), label: two(d.getHours()) + ':00' });
        d.setHours(d.getHours() + 3);
      }
      return out;
    }
    const step = range === '7d' ? 1 : 5;
    let day = new Date(d.getFullYear(), d.getMonth(), d.getDate());
    if (day.getTime() < from) day = new Date(day.getFullYear(), day.getMonth(), day.getDate() + 1);
    for (let i = 0; i < 40 && day.getTime() < to; i++) {
      out.push({ t: day.getTime(), label: (day.getMonth() + 1) + '/' + day.getDate() });
      day = new Date(day.getFullYear(), day.getMonth(), day.getDate() + step);
    }
    return out;
  }

  /** 점들을 이어진 조각으로 — 다음 점이 바로 다음 칸이 아니면 끊는다. */
  function segments(points, bucket) {
    const out = [];
    let cur = [];
    points.forEach((p, i) => {
      if (i > 0 && p.t_ms - points[i - 1].t_ms > bucket) {
        out.push(cur);
        cur = [];
      }
      cur.push(p);
    });
    if (cur.length) out.push(cur);
    return out;
  }

  function summaryText(metric, data, points) {
    const parts = [];
    if (points.length) {
      const lo = points.reduce((m, p) => Math.min(m, p.min), Infinity);
      const hi = points.reduce((m, p) => Math.max(m, p.max), -Infinity);
      const n = points.reduce((m, p) => m + p.n, 0);
      const avg = points.reduce((m, p) => m + p.avg * p.n, 0) / Math.max(n, 1);
      parts.push(T('stat_min', { v: fmtValue(metric, lo) }), T('stat_avg', { v: fmtValue(metric, avg) }), T('stat_max', { v: fmtValue(metric, hi) }));
    }
    parts.push(T('stat_samples', { n: data.sample_count }), T('stat_gaps', { n: data.gaps.length }), T('stat_glitches', { n: data.glitches.length }));
    return parts.join(' · ');
  }

  function draw() {
    const svg = $('hist-svg');
    const data = state.data;
    const metric = state.metric;
    $('hist-axis').textContent = T(AXIS_KEY[metric]);
    while (svg.lastChild) svg.removeChild(svg.lastChild);
    svg.appendChild(svgEl('title', { id: 'hist-svg-title' }, T('chart_title', { title: T('title'), metric: metricLabel(metric), range: rangeLabel(state.range) })));
    // 그리는 순간의 컨테이너 너비로 그린다. 홈 탭이 숨어 있으면(설정 탭에서 언어·테마를 바꾼 직후 …) 너비가 0 이라 대체 너비(640)로 그려 두고, 보이게 되어 너비가 잡히면
    // ResizeObserver 가 다시 그린다(start) — 대체 너비 그림이 좁은 칸에 줄어 들어가 축 글자가 ~8px 로 작아지던 회귀(R13 T-F 3)
    const measured = Math.round(svg.getBoundingClientRect().width);
    state.drawnWidth = measured;
    const width = Math.max(320, measured || 640);
    svg.setAttribute('viewBox', '0 0 ' + width + ' ' + HEIGHT);
    svg.setAttribute('height', String(HEIGHT));
    if (!data) return;
    const series = data.series[metric];
    const points = series ? series.points : [];
    const plotW = width - PAD.l - PAD.r;
    const plotH = HEIGHT - PAD.t - PAD.b;
    const top = yMax(metric, data, points);
    const x = (t) => PAD.l + ((t - data.from_ms) / (data.to_ms - data.from_ms)) * plotW;
    const y = (v) => PAD.t + plotH - (Math.min(Math.max(v, 0), top) / top) * plotH;
    const clampX = (t) => Math.min(Math.max(x(t), PAD.l), PAD.l + plotW);

    // 바탕 눈금(가로 4줄)과 세로축 글자
    const grid = svgEl('g', { class: 'hist-grid' });
    [0, 0.25, 0.5, 0.75, 1].forEach((f) => {
      const yy = PAD.t + plotH - f * plotH;
      grid.appendChild(svgEl('line', { x1: PAD.l, x2: PAD.l + plotW, y1: yy, y2: yy }));
      grid.appendChild(svgEl('text', { x: PAD.l - 6, y: yy + 4, 'text-anchor': 'end' }, fmtValue(metric, f * top)));
    });
    ticks(data.from_ms, data.to_ms, state.range).forEach((tk) => {
      const xx = x(tk.t);
      grid.appendChild(svgEl('line', { class: 'hist-vtick', x1: xx, x2: xx, y1: PAD.t, y2: PAD.t + plotH }));
      grid.appendChild(svgEl('text', { x: xx, y: HEIGHT - 6, 'text-anchor': 'middle' }, tk.label));
    });
    svg.appendChild(grid);

    // 작업 모드 실행 구간 = 옅은 띠(이름은 아래 목록과 <title>)
    const runs = svgEl('g', { class: 'hist-runs' });
    data.runs.forEach((r) => {
      const x0 = clampX(r.start_ms);
      const x1 = clampX(r.end_ms === null ? data.now_ms : r.end_ms);
      const band = svgEl('rect', { x: x0, y: PAD.t, width: Math.max(2, x1 - x0), height: plotH });
      band.appendChild(svgEl('title', {}, r.name + ' · ' + when(r.start_ms, state.range) + ' – ' + (r.end_ms === null ? T('live') : when(r.end_ms, state.range))));
      runs.appendChild(band);
    });
    svg.appendChild(runs);

    // 최저~최고 띠 + 평균 선(칸이 이어진 조각마다, 끊긴 곳은 그리지 않는다)
    const segs = segments(points, data.bucket_ms);
    const area = svgEl('path', { class: 'hist-area', d: segs.map((s) => {
      const upper = s.map((p, i) => (i ? 'L' : 'M') + x(p.t_ms + data.bucket_ms / 2).toFixed(1) + ' ' + y(p.max).toFixed(1)).join(' ');
      const lower = s.slice().reverse().map((p) => 'L' + x(p.t_ms + data.bucket_ms / 2).toFixed(1) + ' ' + y(p.min).toFixed(1)).join(' ');
      return upper + ' ' + lower + ' Z';
    }).join(' ') });
    svg.appendChild(area);
    // 선 그리기 움직임은 사용자가 기간·항목을 바꿨거나 처음 그릴 때 한 번만(60초 갱신마다 다시 움직이지 않는다)
    const line = svgEl('path', { class: state.animate ? 'hist-line hist-anim' : 'hist-line', pathLength: 1, d: segs.map((s) => s.map((p, i) =>
      (i ? 'L' : 'M') + x(p.t_ms + data.bucket_ms / 2).toFixed(1) + ' ' + y(p.avg).toFixed(1)).join(' ')).join(' ') });
    svg.appendChild(line);
    // 이웃 없는 외딴 점은 선이 안 보이므로 점으로
    segs.filter((s) => s.length === 1).forEach((s) => {
      svg.appendChild(svgEl('circle', { class: 'hist-dot', cx: x(s[0].t_ms + data.bucket_ms / 2).toFixed(1), cy: y(s[0].avg).toFixed(1), r: 2.5 }));
    });

    // 끊김 표시 = 세로 점선 + <title>
    const marks = svgEl('g', { class: 'hist-glitches' });
    data.glitches.forEach((g) => {
      const xx = clampX(g.t_ms);
      const ln = svgEl('line', { x1: xx, x2: xx, y1: PAD.t, y2: PAD.t + plotH });
      ln.appendChild(svgEl('title', {}, T('glitches') + ' ' + when(g.t_ms, state.range)));
      marks.appendChild(ln);
    });
    svg.appendChild(marks);

    // 점마다 마우스 대상(투명 칸) + <title>
    const hits = svgEl('g', { class: 'hist-hits' });
    const bw = Math.max(1, (data.bucket_ms / (data.to_ms - data.from_ms)) * plotW);
    points.forEach((p) => {
      const r = svgEl('rect', { x: x(p.t_ms).toFixed(1), y: PAD.t, width: bw.toFixed(1), height: plotH });
      r.appendChild(svgEl('title', {}, when(p.t_ms, state.range) + ' · ' + T('stat_avg', { v: fmtValue(metric, p.avg) }) + ' · ' +
        T('stat_min', { v: fmtValue(metric, p.min) }) + ' · ' + T('stat_max', { v: fmtValue(metric, p.max) })));
      hits.appendChild(r);
    });
    svg.appendChild(hits);
    state.animate = false;
    svg.setAttribute('data-points', String(points.length));
    svg.setAttribute('data-segments', String(segs.length));

    $('hist-empty').hidden = data.sample_count > 0;
    $('hist-nometric').hidden = data.sample_count === 0 || points.length > 0;
    $('hist-summary').textContent = summaryText(metric, data, points);
    $('hist-presentation').hidden = !data.presentation;
    const list = $('hist-runs');
    if (!data.runs.length) {
      fill(list, h('li', { class: 'muted', text: T('no_runs') }));
    } else {
      fill(list, data.runs.slice().reverse().map((r) => h('li', null,
        h('span', { class: 'hist-run-time', text: when(r.start_ms, state.range) + ' – ' + (r.end_ms === null ? T('live') : when(r.end_ms, state.range)) }),
        ' · ', r.name)));
    }
  }

  function setPressed() {
    RANGES.forEach((k) => $('hist-range-' + k).setAttribute('aria-pressed', String(k === state.range)));
    METRICS.forEach((k) => $('hist-metric-' + k).setAttribute('aria-pressed', String(k === state.metric)));
  }

  function homeVisible() {
    const p = $('panel-home');
    return !!p && !p.hidden && !document.hidden;
  }

  async function load() {
    if (!homeVisible()) return;
    await PC.t.ready().catch(() => {});
    const seq = ++state.seq;
    const range = state.range;
    state.loading = true;
    if (!state.data || state.data.range !== range) $('hist-status').textContent = PC.t('dash.common.loading');
    try {
      const data = await PC.bridge.call('history.series', { range: range }, 20000);
      if (seq !== state.seq) return;
      state.data = data;
      $('hist-status').textContent = '';
      draw();
    } catch (err) {
      if (seq !== state.seq) return;
      $('hist-status').textContent = err ? PC.t.errorMessage(err) : T('read_failed');
    } finally {
      if (seq === state.seq) state.loading = false;
    }
  }

  function pickRange(k) {
    if (state.range === k) return;
    state.range = k;
    state.animate = true;
    setPressed();
    if (state.data && state.data.range !== k) state.data = null;
    draw();
    load();
  }

  function pickMetric(k) {
    state.metric = k;
    state.animate = true;
    setPressed();
    draw();
  }

  async function exportCsv() {
    if (state.exporting) return;
    state.exporting = true;
    const btn = $('hist-export');
    const st = $('hist-export-status');
    btn.disabled = true;
    st.className = 'status pending';
    st.textContent = T('picking');
    try {
      const r = await PC.bridge.call('history.export_csv', { range: state.range }, EXPORT_TIMEOUT_MS);
      if (r.saved) {
        st.className = 'status applied';
        st.textContent = T('saved', { name: r.file_name }) + (r.truncated ? ' · ' + T('truncated') : '');
      } else {
        st.className = 'status';
        st.textContent = T('canceled');
      }
    } catch (err) {
      st.className = 'status failed';
      st.textContent = err ? PC.t.errorMessage(err) : T('read_failed');
    } finally {
      state.exporting = false;
      btn.disabled = false;
    }
  }

  function start() {
    if (!$('card-history')) return;
    RANGES.forEach((k) => $('hist-range-' + k).addEventListener('click', () => pickRange(k)));
    METRICS.forEach((k) => $('hist-metric-' + k).addEventListener('click', () => pickMetric(k)));
    // 언어가 바뀌면 받아 둔 값으로 글자만 다시 그린다(값은 그대로 — 60초 갱신을 기다리지 않는다). 표를 처음 받을 때도 불린다
    PC.t.onChange(() => { if (state.data) draw(); });
    $('hist-export').addEventListener('click', exportCsv);
    const tab = $('tab-home');
    if (tab) tab.addEventListener('click', () => setTimeout(load, 0));
    PC.bridge.on('navigate', (d) => { if (d && d.tab === 'home') setTimeout(load, 0); });
    // 그래프 칸의 너비가 바뀌면(창 크기 · 숨었던 홈 탭이 보임 · 스크롤 막대 · 언어·글자 크기로 줄바꿈이 바뀜) 지금 너비로 다시 그린다.
    // ResizeObserver 가 없는 환경에서만 창 크기 변화(150ms 모음)로 대신한다
    const svgEl0 = $('hist-svg');
    if (typeof global.ResizeObserver === 'function') {
      new global.ResizeObserver(() => {
        const w = Math.round(svgEl0.getBoundingClientRect().width);
        if (w > 0 && w !== state.drawnWidth && state.data) draw();
      }).observe(svgEl0);
    } else {
      let resizeTimer = 0;
      global.addEventListener('resize', () => {
        clearTimeout(resizeTimer);
        resizeTimer = setTimeout(() => { if (homeVisible()) draw(); }, 150);
      });
    }
    setPressed();
    setInterval(() => { if (!state.loading) load(); }, REFRESH_MS);
    // main.js 가 처음 보일 탭을 정한 뒤에 본다
    setTimeout(load, 0);
  }

  global.PC.history = { load: load, draw: draw, state: state, segments: segments, ticks: ticks, fmtValue: fmtValue, T: T };
  start();
})(window);
