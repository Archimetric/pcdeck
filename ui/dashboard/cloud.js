'use strict';
/* 클라우드 카드 (F-03.13~F-03.15 · IF-05): 동기화 루트마다 [미리보기] -> [온라인 전용으로 바꾸기] -> 5분 뒤 실제 효과.
   - 루트가 하나도 없으면(또는 읽지 못하면) 카드를 **DOM 에 만들지 않는다**(F-03.13 · AC-17). 설정 탭에는 "감지된 클라우드 없음" 한 줄만 둔다.
   - 신뢰 표시: verified = "확인됨", 그 밖 = "실험적" — 실험적이면 확인 대화를 한 번 더 둔다(F-03.15).
   - "변경 중인 파일은 내려가지 않을 수 있음"(IF-05 ③). 효과는 **재어서만** 말한다: 적용 직후에는 "요청함"이고, 늘어난 공간은 cloud.verify 가
     돌려준 값으로만 보인다(0 이면 "효과 없음"). */
(function (global) {
  const PC = global.PC;
  const M = PC.storModel;
  const T = PC.storText;
  const F = PC.format;
  const h = PC.dom.h;
  const $ = (id) => document.getElementById(id);
  const FINAL = ['verified', 'no_effect', 'partial', 'failed'];

  let roots = [];
  let sig = null;
  let rootsFailed = false;
  let verifying = false;
  const views = new Map(); // 루트 번호 -> { path, pv, msg, kind } (다시 그려도 입력 · 미리보기가 남는다)
  const actions = []; // 이번 실행 중 요청한 것 { id, name, at, result, bytes }

  const trustOf = (r) => (r.trust_level === 'verified' ? 'verified' : (r.trust_level === 'unsupported' ? 'unsupported' : 'experimental'));

  function view(r) {
    if (!views.has(r.id)) views.set(r.id, { path: r.display_path, pv: null, msg: '', kind: '' });
    return views.get(r.id);
  }

  function settingsLine() {
    // 설정 탭: 루트가 없을 때만 "감지된 클라우드 없음" 한 줄 (루트가 있으면 이 카드는 숨는다)
    const el = $('set-cloud-none');
    if (!el) return;
    $('set-cloud-card').hidden = roots.length > 0;
    el.textContent = roots.length > 0 ? '' : (rootsFailed ? PC.t('dash.storage.cloud_unknown') : PC.t('dash.storage.cloud_none'));
  }

  // ---------- 적용 ----------

  async function doApply(r, v, confirmExperimental) {
    const args = { token: v.pv.token };
    if (confirmExperimental) args.confirm_experimental = true;
    try {
      const res = await PC.bridge.call('cloud.apply', args, 20000);
      actions.unshift({ id: res.action_id, name: r.display_name, at: Date.now(), result: 'requested', bytes: null });
      v.pv = null;
      v.msg = { key: 'dash.cloud.requested' };
      v.kind = 'applied';
      render();
      PC.storScan.track('cloud_apply');
    } catch (e) {
      if (e && e.code === 'PREVIEW_EXPIRED') v.pv = null;
      v.msg = { text: e && e.code === 'CLIENT_NOT_RUNNING' ? M.errText(e) : null, key: 'dash.cloud.apply_failed', why: M.errText(e), retry: !!(e && e.code === 'PREVIEW_EXPIRED') };
      v.kind = 'failed';
      render();
    }
  }

  function experimentalStep(r, v) {
    PC.storDialog.open({
      title: PC.t('dash.cloud.experimental_title'),
      body: h('p', { text: PC.t('dash.cloud.experimental_body', { name: r.display_name, changing: T.CLOUD_CHANGING }) }),
      buttons: [
        { key: 'cancel', label: PC.t('dash.common.cancel'), onClick: (d) => d.close() },
        { key: 'go', label: PC.t('dash.cloud.confirm_btn'), kind: 'danger', onClick: (d) => { d.close(); doApply(r, v, true); } },
      ],
    });
  }

  function confirmApply(r, v) {
    const pv = v.pv;
    const experimental = trustOf(r) !== 'verified' || pv.experimental === true;
    PC.storDialog.open({
      title: PC.t('dash.cloud.confirm_title'),
      body: [
        h('ul', { class: 'plain-list' },
          h('li', { text: PC.t('dash.cloud.files_line', { n: pv.files, gb: M.size(pv.bytes) }) }),
          pv.pinned > 0 ? h('li', { text: PC.t('dash.cloud.pinned_line', { n: pv.pinned }) }) : null),
        h('p', { class: 'warn-line flat', text: T.CLOUD_CHANGING }),
        h('p', { text: PC.t('dash.cloud.confirm_body') }),
        experimental ? h('p', { class: 'warn-line strong flat', text: PC.t('dash.cloud.confirm_experimental') }) : null,
      ],
      buttons: [
        { key: 'cancel', label: PC.t('dash.common.cancel'), onClick: (d) => d.close() },
        { key: 'go', label: experimental ? PC.t('dash.cloud.go_btn') : PC.t('dash.cloud.apply_btn'), kind: 'primary',
          onClick: (d) => { d.close(); if (experimental) experimentalStep(r, v); else doApply(r, v, false); } },
      ],
    });
  }

  async function previewRoot(r, v) {
    const input = $('cloud-path-' + r.id);
    v.path = input ? input.value.trim() : v.path;
    v.pv = null;
    try {
      const res = await PC.bridge.call('cloud.preview', { root_id: r.id, path: v.path }, 60000);
      v.pv = { token: res.token, files: M.num(res.files_matched, 0), bytes: M.num(res.bytes_local, 0), pinned: M.num(res.skipped_pinned, 0),
        experimental: res.experimental === true };
      v.msg = '';
      v.kind = '';
    } catch (e) {
      v.msg = e && e.code === 'NOT_UNDER_ROOT' ? { key: 'dash.cloud.not_under_root', name: r.display_name } : { key: 'dash.cloud.preview_failed', why: M.errText(e) };
      v.kind = 'failed';
    }
    render();
  }

  // ---------- 그리기 ----------

  function previewEl(r, v) {
    if (!v.pv) return null;
    const off = r.client_running === false;
    return h('div', { class: 'cloud-preview', data: { files: v.pv.files } },
      h('ul', { class: 'plain-list' },
        h('li', { text: PC.t('dash.cloud.files_line', { n: v.pv.files, gb: M.size(v.pv.bytes) }) }),
        v.pv.pinned > 0 ? h('li', { text: PC.t('dash.cloud.pinned_line', { n: v.pv.pinned }) }) : null),
      h('p', { class: 'warn-line flat', text: T.CLOUD_CHANGING }),
      h('p', { class: 'hint', text: PC.t('dash.cloud.measure_hint', { no_effect: T.NO_EFFECT }) }),
      h('button', { type: 'button', class: 'primary', text: PC.t('dash.cloud.apply_btn'), disabled: off || v.pv.files === 0 || PC.storScan.busy(),
        on: { click: () => confirmApply(r, v) } }));
  }

  function rootEl(r) {
    const v = view(r);
    const trust = trustOf(r);
    const off = r.client_running === false;
    const idp = 'cloud-path-' + r.id;
    return h('section', { class: 'cloud-root', data: { rootId: r.id, trust: trust } },
      h('h3', { class: 'sub' }, r.display_name + ' ', h('span', { class: 'tag' + (trust === 'verified' ? ' live' : ''), text: T.TRUST_LABEL[trust] })),
      h('p', { class: 'hint', text: r.display_path }),
      trust === 'experimental' ? h('p', { class: 'warn-line flat', text: PC.t('dash.cloud.experimental_note') }) : null,
      trust === 'unsupported' ? h('p', { class: 'warn-line flat', text: PC.t('dash.cloud.unsupported_note') }) : null,
      off ? h('p', { class: 'warn-line strong flat', text: T.cloudOff(r.display_name) }) : null,
      trust === 'unsupported' ? null : h('div', { class: 'row' },
        h('label', { for: idp, class: 'inline', text: PC.t('dash.cloud.folder_label') }),
        h('input', { type: 'text', id: idp, value: v.path, size: 48, autocomplete: 'off', 'aria-describedby': idp + '-h' }),
        h('button', { type: 'button', text: PC.t('dash.cloud.preview_btn'), disabled: PC.storScan.busy(), on: { click: () => previewRoot(r, v) } })),
      trust === 'unsupported' ? null : h('p', { class: 'hint', id: idp + '-h', text: PC.t('dash.cloud.folder_hint', { name: r.display_name }) }),
      previewEl(r, v),
      v.msg ? h('p', { class: 'status ' + v.kind, role: 'status', text: msgText(v.msg) }) : null);
  }

  /** 안내 줄 한 개(v.msg)를 지금 언어 글자로 — 언어가 바뀌면 같은 값으로 다시 쓴다. 문자열은 그대로(시험 호환). */
  function msgText(m) {
    if (typeof m === 'string') return m;
    if (m.text) return m.text;
    return PC.t(m.key, { name: m.name, why: m.why }) + (m.retry ? PC.t('dash.cloud.apply_retry') : '');
  }

  function actionText(a) {
    const p = { name: a.name, when: F.clockTime(a.at), gb: M.size(a.bytes || 0), effect: T.NO_EFFECT };
    if (a.result === 'verified') return PC.t('dash.cloud.act_verified', p);
    if (a.result === 'no_effect') return PC.t('dash.cloud.act_no_effect', p);
    if (a.result === 'partial') return PC.t('dash.cloud.act_partial', p);
    if (a.result === 'failed') return PC.t('dash.cloud.act_failed', p);
    return PC.t('dash.cloud.act_waiting', p);
  }

  function renderActions() {
    const el = $('cloud-actions');
    if (!el) return;
    PC.dom.fill(el, actions.slice(0, 10).map((a) => h('li', { data: { action: a.id, result: a.result }, text: actionText(a) })));
  }

  function render() {
    const host = $('cloud-host');
    // 다시 그려도 쓰던 경로가 사라지지 않게 입력칸의 지금 값을 먼저 챙긴다
    roots.forEach((r) => {
      const input = $('cloud-path-' + r.id);
      if (input) view(r).path = input.value;
    });
    if (roots.length === 0) {
      PC.dom.fill(host);
      return;
    }
    PC.dom.fill(host, h('article', { class: 'card', id: 'cloud-card', 'aria-labelledby': 'h-cloud' },
      h('h2', { id: 'h-cloud', text: PC.t('dash.cloud.title') }),
      h('p', { class: 'hint', text: PC.t('dash.cloud.hint') }),
      roots.map(rootEl),
      h('h3', { class: 'sub', text: PC.t('dash.cloud.actions_title') }),
      h('ul', { class: 'plain-list', id: 'cloud-actions' })));
    renderActions();
  }

  /** 진행 중인 요청의 효과를 본체에서 읽는다. 예약 시각 전이면 본체가 "아직" 이라고만 답한다(재측정은 본체의 예약이 한다). */
  async function verifyPending() {
    const open = actions.filter((a) => FINAL.indexOf(a.result) < 0);
    if (verifying || open.length === 0) return;
    verifying = true;
    for (let i = 0; i < open.length; i += 1) {
      try {
        const r = await PC.bridge.call('cloud.verify', { action_id: open[i].id }, 60000);
        if (r && FINAL.indexOf(r.result) >= 0) {
          open[i].result = r.result;
          open[i].bytes = M.num(r.verified_freed_bytes, 0);
        }
      } catch (e) {
        // 읽지 못하면 다음 주기에 다시 묻는다
      }
    }
    verifying = false;
    renderActions();
  }

  async function reload() {
    await PC.t.ready().catch(() => {});
    let list = [];
    rootsFailed = false;
    try {
      const r = await PC.bridge.call('cloud.roots', null, 20000);
      list = M.arr(Array.isArray(r) ? r : (r && r.roots));
    } catch (e) {
      rootsFailed = true;
    }
    roots = list;
    settingsLine();
    const next = JSON.stringify(roots) + String(PC.storScan.busy());
    if (next !== sig) {
      sig = next;
      render();
    }
    verifyPending();
  }

  function start() {
    PC.storScan.onChange(() => { sig = null; if (roots.length > 0) render(); });
    // 화면 언어가 바뀌면(SPEC-R13 D-1) 카드와 설정 탭 한 줄을 지금 언어로 다시 그린다 — 입력한 경로·미리보기는 그대로, 본체 호출 0
    PC.t.onChange(() => { settingsLine(); if (roots.length > 0) render(); });
  }

  global.PC.cloud = { start: start, reload: reload };
})(window);
