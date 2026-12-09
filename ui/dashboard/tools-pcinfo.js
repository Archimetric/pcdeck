'use strict';
/* 도구 → 이 PC 정보 (R12-T6, F-34 · AC-107 · AC-108 · SPEC-R12 M-7 ① ②).
   명령: tools.pcinfo.get → {cpu{name, logical_cores, altered}, memory_bytes, gpus[], drives[], os{edition, build, display_version}, device_name, serial_masked, altered} ·
   tools.pcinfo.reveal_serial → {serial, altered}(발표 모드면 LOCAL_REFUSED — 이 화면 자신의 문구 "발표 모드에서는 보이지 않습니다" 로 보인다.
   오류 표의 LOCAL_REFUSED 기본 문구는 기기 간 거절용이라 쓰지 않는다).
   - 한 화면, [복사] 없음. 일련번호는 가린 값 + [보이기](누르면 그때만 본체에 묻고, 다른 화면으로 가면 다시 가린다).
   - 메모리 = 본체 값(GlobalMemoryStatusEx 의 물리 메모리 총량 — Windows 가 쓸 수 있는 양)을 "사용 가능 15.7 GB" 로 출처를 밝혀 보인다.
     '설정 > 시스템 > 정보' 의 설치된 메모리(예: 16 GB)와 다를 수 있다는 안내를 같이 둔다(AC-107 비교 주의).
   - 캡처 제외(M-7 ①)는 tools.js 가 화면 전환 때 본체에 알리고, 제외가 걸리지 않았으면 여기 경고 줄을 켠다. */
(function (global) {
  const PC = global.PC;
  const U = PC.toolsUi;
  const F = PC.format;
  const h = PC.dom.h;
  const t = U.t;

  const S = { data: null, serial: null, loaded: false, loading: null, pane: null, captureWarn: false };

  function check(r) {
    U.need(r, { cpu: 'object', memory_bytes: '?number', gpus: 'array', drives: 'array', os: 'object', device_name: '?string', serial_masked: '?string', altered: 'bool' }, 'tools.pcinfo.get');
    U.need(r.cpu, { name: '?string', logical_cores: '?number' }, 'tools.pcinfo.get.cpu');
    U.need(r.os, { edition: '?string', display_version: '?string' }, 'tools.pcinfo.get.os');
    r.gpus.forEach((g, i) => U.need(g, { name: 'string', vram_bytes: '?number' }, 'tools.pcinfo.get.gpus[' + i + ']'));
    r.drives.forEach((d, i) => U.need(d, { letter: 'string', total_bytes: '?number', free_bytes: '?number', fs: '?string' }, 'tools.pcinfo.get.drives[' + i + ']'));
    return r;
  }

  const msgEl = () => (S.pane ? S.pane.querySelector('.tl-msg') : null);
  const say = (text, failed) => U.setMsg(msgEl(), text, failed);
  const unknown = () => h('span', { class: 'muted', text: t('tools.ui.pc.unknown') });
  const alteredTag = (on) => (on ? U.tags([[t('tools.ui.pc.altered'), 'tl-alt']]) : null);

  async function load() {
    if (!S.loading) {
      S.loading = (async () => {
        try {
          S.data = check(await U.call('tools.pcinfo.get', undefined, U.LIST_MS));
          S.loaded = true;
          render();
        } catch (e) {
          S.loaded = true;
          render();
          say(t('tools.ui.list_failed', { why: U.errText(e) }), true);
        }
      })().finally(() => { S.loading = null; });
    }
    return S.loading;
  }

  async function reveal() {
    say('');
    try {
      const r = U.need(await U.call('tools.pcinfo.reveal_serial', undefined, U.LIST_MS), { serial: '?string' }, 'tools.pcinfo.reveal_serial');
      S.serial = typeof r.serial === 'string' ? r.serial : '';
      render();
    } catch (e) {
      S.serial = null;
      render();
      say(e && e.code === 'LOCAL_REFUSED' ? t('tools.ui.pc.presentation_refused') : U.errText(e), true);
    }
  }

  function hideSerial() {
    if (S.serial === null) return;
    S.serial = null;
    render();
  }

  function dd(kids) {
    return h('dd', {}, kids);
  }

  function rows(d) {
    const out = [];
    const cpu = d.cpu;
    out.push(h('dt', { text: t('tools.ui.pc.cpu') }), dd(cpu.name ? [h('span', { text: cpu.name }), alteredTag(cpu.altered),
      typeof cpu.logical_cores === 'number' ? h('span', { class: 'muted', text: ' · ' + t('tools.ui.pc.cores', { n: cpu.logical_cores }) }) : null] : unknown()));
    out.push(h('dt', { text: t('tools.ui.pc.memory') }), dd(typeof d.memory_bytes === 'number'
      ? [h('span', { text: t('tools.ui.pc.memory_value', { gb: F.fmtGb(d.memory_bytes) }) }), h('div', { class: 'muted', text: t('tools.ui.pc.memory_hint') })] : unknown()));
    out.push(h('dt', { text: t('tools.ui.pc.gpu') }), dd(d.gpus.length ? d.gpus.map((g) => h('div', {}, h('span', { text: g.name }), alteredTag(g.altered),
      typeof g.vram_bytes === 'number' && g.vram_bytes > 0 ? h('span', { class: 'muted', text: ' · ' + t('tools.ui.pc.vram', { gb: F.fmtGb(g.vram_bytes) }) }) : null)) : unknown()));
    out.push(h('dt', { text: t('tools.ui.pc.drives') }), dd(d.drives.length ? d.drives.map((x) => h('div', {},
      h('span', { class: 'tl-k', text: x.letter }), x.fs ? h('span', { class: 'muted', text: x.fs + ' · ' }) : null, alteredTag(x.altered),
      h('span', { text: typeof x.total_bytes === 'number' && typeof x.free_bytes === 'number'
        ? t('tools.ui.pc.drive_value', { total: F.fmtGb(x.total_bytes), free: F.fmtGb(x.free_bytes) }) : t('tools.ui.pc.unknown') }))) : unknown()));
    const os = d.os;
    const osText = [os.edition, os.display_version].filter((s) => typeof s === 'string' && s !== '').join(' ');
    out.push(h('dt', { text: t('tools.ui.pc.windows') }), dd([osText ? h('span', { text: osText }) : unknown(), alteredTag(os.altered),
      os.build !== null && os.build !== undefined && os.build !== '' ? h('span', { class: 'muted', text: ' · ' + t('tools.ui.pc.build', { build: String(os.build) }) }) : null]));
    out.push(h('dt', { text: t('tools.ui.pc.device') }), dd(d.device_name ? h('span', { text: d.device_name }) : unknown()));
    const shown = S.serial !== null ? S.serial : d.serial_masked;
    out.push(h('dt', { text: t('tools.ui.pc.serial') }), dd(d.serial_masked === null ? unknown() : [
      h('span', { class: 'tl-mono', text: shown || '' }), ' ',
      S.serial === null
        ? h('button', { type: 'button', class: 'tl-mini', text: t('tools.ui.pc.reveal'), on: { click: reveal } })
        : h('button', { type: 'button', class: 'tl-mini', text: t('tools.ui.pc.hide'), on: { click: hideSerial } })]));
    return out;
  }

  function render() {
    if (!S.pane) return;
    const keep = msgEl() ? [msgEl().textContent, msgEl().classList.contains('failed')] : ['', false];
    const d = S.data;
    PC.dom.fill(S.pane,
      h('div', { class: 'tl-bar' },
        d ? null : h('span', { class: 'tl-count', text: S.loaded ? '' : t('tools.ui.loading') }),
        h('button', { type: 'button', text: t('tools.ui.reload'), on: { click: () => { say(''); load(); } } })),
      S.captureWarn ? h('p', { class: 'tl-note warn', role: 'alert', text: t('tools.ui.pc.capture_warn') }) : null,
      h('p', { class: 'tl-msg', role: 'status' }),
      d ? h('div', { class: 'tl-pc' }, h('dl', { class: 'tl-dl' }, rows(d)), d.altered ? h('p', { class: 'tl-note', text: t('tools.ui.pc.altered') }) : null) : null);
    U.setMsg(msgEl(), keep[0], keep[1]);
  }

  function mount(pane) {
    S.pane = pane;
    render();
  }

  function refresh(force) {
    return force || !S.data ? load() : Promise.resolve();
  }

  /** 화면을 떠날 때 — 보인 일련번호를 다시 가린다(화면 공유 중 남지 않게). */
  function onHide() {
    S.serial = null;
    if (S.pane) render();
  }

  function setCaptureWarn(on) {
    if (S.captureWarn === !!on) return;
    S.captureWarn = !!on;
    render();
  }

  function reset() {
    S.data = null;
    S.serial = null;
    S.loaded = false;
  }

  global.PC.toolsPc = { mount: mount, refresh: refresh, render: render, reset: reset, onHide: onHide, setCaptureWarn: setCaptureWarn, state: () => S };
})(window);
