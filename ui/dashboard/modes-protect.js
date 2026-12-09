'use strict';
/* 작업 연결 보호 목록 화면 (F-02.2·F-18.2): 내장 항목은 보여 주기만 하고(뺄 수 없다), 사용자가 더한 항목만 편집한다.
   더한 항목은 설정 protected_extra_json 에 JSON 배열로 저장된다(본체가 같은 규칙으로 다시 검사한다).
   같은 "더하기" 흐름을 여러 화면이 쓴다(R2c-T3b): 작업 모드 탭의 카드가 기본 화면이고, 일괄 최적화 탭이 attach 로 자기 입력칸을
   붙인다. 저장된 값은 하나(protected_extra_json)라서 어느 화면에서 바꿔도 붙어 있는 모든 화면의 목록이 같이 바뀐다. */
(function (global) {
  const PC = global.PC;
  const I = PC.modesInfo;
  const h = PC.dom.h;
  const $ = (id) => document.getElementById(id);
  const KEY = 'protected_extra_json';
  const MAX = 200;

  /** 내장 보호 항목 11줄 — 글자는 문구 표(dash.protect.bNN_title · bNN_desc). 줄 수 = builtinCount. */
  const BUILTIN = ['b01', 'b02', 'b03', 'b04', 'b05', 'b06', 'b07', 'b08', 'b09', 'b10', 'b11'];
  const t = (key, params) => PC.t('dash.protect.' + key, params);

  /** 화면 하나 = 입력칸·더하기 단추·상태 줄·더한 항목 목록(·내장 목록)의 요소 id 묶음. */
  const BASE = { name: 'prot-name', add: 'prot-add', status: 'prot-status', extra: 'prot-extra', builtin: 'prot-builtin' };
  const views = [BASE];
  let extra = [];
  let supported = true;
  let onChange = null;

  function normalize(raw) {
    const name = raw.trim();
    if (name === '' || name.length > 260) return null;
    if (/[\\/:\u0000-\u001f]/.test(name)) return null;
    return name.indexOf('.') >= 0 ? name : name + '.exe';
  }

  function status(v, text, kind) {
    const el = $(v.status);
    if (!el) return;
    el.className = 'status ' + (kind || '');
    el.textContent = text || '';
  }

  async function store(v, next) {
    try {
      const r = await PC.bridge.call('config.set', { key: KEY, value: JSON.stringify(next) });
      extra = next;
      // 본체가 엔진의 판정 경로 확인(ack)까지 마치면 applied — 아니면 적용 대기로 보인다 (F-00.12)
      const applied = r.entry && r.entry.state === 'applied';
      status(v, t(applied ? 'saved_applied' : 'saved_pending'), applied ? 'applied' : 'pending');
      if (onChange) onChange();
    } catch (e) {
      status(v, t('save_failed', { why: I.errText(e) }), 'failed');
    }
    render();
  }

  function add(v) {
    const name = normalize($(v.name).value);
    if (name === null) {
      status(v, t('name_invalid'), 'failed');
      return;
    }
    if (extra.some((x) => x.toLowerCase() === name.toLowerCase())) {
      status(v, t('already_listed', { name: name }), 'failed');
      return;
    }
    if (extra.length >= MAX) {
      status(v, t('max_reached', { max: MAX }), 'failed');
      return;
    }
    $(v.name).value = '';
    store(v, extra.concat([name]));
  }

  function renderView(v) {
    if (!$(v.extra)) return;
    if (v.builtin && $(v.builtin)) {
      PC.dom.fill($(v.builtin), BUILTIN.map((b) => h('li', {}, h('strong', { text: t(b + '_title') }), ' — ', t(b + '_desc'))));
    }
    const list = $(v.extra);
    if (!supported) {
      PC.dom.fill(list, h('li', { class: 'muted', text: t('user_list_unreadable') }));
    } else if (extra.length === 0) {
      PC.dom.fill(list, h('li', { class: 'muted', text: t('none_added') }));
    } else {
      PC.dom.fill(list, extra.map((x) => h('li', { class: 'row' }, h('span', { text: I.isPresentation() ? PC.dom.MASK : x }),
        h('button', { type: 'button', class: 'linklike', 'aria-label': I.isPresentation() ? t('remove_masked') : t('remove_label', { name: x }), text: t('remove'),
          on: { click: () => store(v, extra.filter((y) => y !== x)) } }))));
    }
    $(v.name).disabled = !supported || I.isPresentation();
    $(v.add).disabled = !supported || I.isPresentation();
  }

  function render() {
    views.forEach(renderView);
  }

  async function refresh() {
    try {
      const r = await PC.bridge.call('config.get', { keys: [KEY] });
      const arr = JSON.parse(r.entries[0].value);
      extra = Array.isArray(arr) ? arr.filter((x) => typeof x === 'string') : [];
      supported = true;
    } catch (e) {
      supported = !(e && e.code === 'INVALID_REQUEST');
      if (supported) views.forEach((v) => status(v, t('read_failed', { why: I.errText(e) }), 'failed'));
    }
    render();
  }

  /** 사용자가 더한 보호 이름인가 — 지금 저장된 값을 새로 읽어 본체와 같은 규칙(앞뒤 공백 제거, 확장자 없으면 .exe, 대소문자 무시)으로 견준다.
      읽지 못하면 reject(부른 쪽이 결정한다 — 저장 때 본체가 다시 거른다). */
  async function isUserListed(exe) {
    const r = await PC.bridge.call('config.get', { keys: [KEY] });
    const arr = JSON.parse(r.entries[0].value);
    const want = String(exe).trim().toLowerCase();
    const full = (x) => { const t = x.trim(); return (t.indexOf('.') >= 0 ? t : t + '.exe').toLowerCase(); };
    return Array.isArray(arr) && arr.some((x) => typeof x === 'string' && full(x) === want);
  }

  function wire(v) {
    $(v.add).addEventListener('click', () => add(v));
    $(v.name).addEventListener('keydown', (ev) => { if (ev.key === 'Enter') add(v); });
  }

  function start() {
    wire(BASE);
  }

  /** 다른 화면의 입력칸을 같은 흐름에 붙인다: view = {name, add, status, extra} 요소 id, changed = 저장에 성공한 뒤 부를 함수. */
  function attach(view, changed) {
    views.push(view);
    onChange = changed || onChange;
    wire(view);
    renderView(view);
  }

  // 언어가 바뀌면 붙어 있는 모든 화면(작업 모드 탭·일괄 최적화 탭)의 목록을 다시 그린다(내장 목록·더한 항목·단추 글자)
  PC.t.onChange(render);

  global.PC.modesProtect = { start: start, attach: attach, refresh: refresh, builtinCount: BUILTIN.length, isUserListed: isUserListed };
})(window);
