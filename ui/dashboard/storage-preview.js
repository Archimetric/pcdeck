'use strict';
/* 정리 미리보기(F-03.4) -> 보관함 위치 -> 확인 대화(F-03.6) -> 실행(storage.execute).
   - 미리보기는 항목마다 처분 · 되돌리기 여부 · 같은 드라이브 문구를 보여 주고, 합계에 **되돌릴 수 없는 항목 수**를 싣는다.
   - 실행은 미리보기 토큰(1회용 · 10분) 하나로만 한다. 토큰은 미리보기 때의 항목 묶음에 묶여 있으므로, 미리보기를 연 뒤 체크가 바뀌면
     미리보기를 닫는다(화면에 보이는 것과 실행되는 것이 어긋나지 않게).
   - 확인 대화는 닫으면 DOM 에서 빠진다(storage-dialog.js).
   - 실험적 클라우드 항목은 목록에서 선택할 수 없으므로(storage-model.js normItem) 여기에는 오지 않는다 — 본체 storage.execute 가 그런 항목을
     건너뛰기 때문에 2차 확인을 받고 보내면 사용자만 속는다. 그 확인은 클라우드 카드(cloud.apply confirm_experimental)에만 있다. */
(function (global) {
  const PC = global.PC;
  const M = PC.storModel;
  const T = PC.storText;
  const h = PC.dom.h;
  const $ = (id) => document.getElementById(id);
  const LONG = 20000;
  const MAX_ROWS = 200;
  /** R12 새 규칙의 글자(본체 문구 표 키 — 한국어·영어). */
  const tt = (key, params) => PC.wsText.t(key, params);
  const actionLabel = (d) => T.ACTION_LABEL[d] || (d === 'delete_irreversible' ? tt('tools.ui.storage.action_irreversible') : d);

  let pv = null; // 지금 열려 있는 미리보기 (정규화한 응답)
  let busy = false;

  function note(text, kind) {
    const el = $('stor-preview-status');
    el.className = 'status ' + (kind || '');
    el.textContent = text || '';
  }

  function close() {
    pv = null;
    $('stor-preview-card').hidden = true;
    PC.dom.fill($('stor-preview-body'));
  }

  function itemsById() {
    return new Map(PC.storItems.items().map((it) => [it.id, it]));
  }

  function rowEl(p, byId) {
    const it = byId.get(p.id);
    // 경고 줄: 응답의 글자는 받은 시점의 언어로 굳으므로 같은 자리의 코드(warn_codes)로 표에서 지금 언어 문구를 다시 찾는다(R13 T-F 5)
    const lines = M.warnLines(p.warn, p.warnCodes);
    if (p.sameVolume === true && p.warnCodes.indexOf(M.WARN.sameDrive) < 0) lines.push(T.SAME_DRIVE);
    if (it && it.category === 'work_folder' && p.warnCodes.indexOf(M.WARN.git) < 0) lines.push(T.GIT_UNKNOWN);
    return h('tr', { data: { id: p.id, disposition: p.disposition } },
      h('th', { scope: 'row', class: 'path-cell' }, it ? PC.storItems.pathEl(it.path, it.short) : PC.t('dash.storage.prev_item_n', { id: p.id })),
      h('td', { text: actionLabel(p.disposition) }),
      h('td', { class: p.reversible ? '' : 'strong-cell', text: p.reversible ? (T.REVERSIBLE_LABEL[p.disposition] || T.REVERSIBLE_LABEL.quarantine) : T.REVERSIBLE_LABEL.delete_regenerable }),
      h('td', { class: 'num', text: M.size(p.size) }),
      h('td', {}, lines.map((w) => h('p', { class: 'warn-line flat', text: w }))));
  }

  function countBy(disposition) {
    return pv.items.filter((p) => p.disposition === disposition).length;
  }

  function render() {
    const t = pv.totals;
    const byId = itemsById();
    const kinds = [['delete_regenerable', T.ACTION_LABEL.delete_regenerable], ['delete_irreversible', actionLabel('delete_irreversible')], ['quarantine', T.ACTION_LABEL.quarantine], ['online_only', PC.t('dash.storage.action.online_short')]]
      .map((k) => [k[1], countBy(k[0])]).filter((k) => k[1] > 0).map((k) => PC.t('dash.storage.kind_count', { label: k[0], n: k[1] }));
    const hasQuarantine = countBy('quarantine') > 0;
    $('stor-preview-card').hidden = false;
    PC.dom.fill($('stor-preview-body'),
      h('ul', { class: 'plain-list' },
        h('li', { text: PC.t('dash.storage.prev_summary', { n: t.count, gb: M.size(t.bytes) }) + (kinds.length ? ' (' + kinds.join(' · ') + ')' : '') }),
        h('li', { class: t.irreversible > 0 ? 'strong-line' : '', text: PC.t('dash.storage.irreversible_count', { n: t.irreversible }) }),
        h('li', { text: PC.t('dash.storage.prev_freed_now', { gb: M.size(t.freedNow) }) })),
      M.warnLines(pv.vaultWarn, pv.vaultWarnCodes).map((w) => h('p', { class: 'warn-line strong flat', text: w })),
      pv.needsRoot ? h('p', { class: 'note warn', text: T.NEEDS_ROOT + PC.t('dash.storage.prev_needs_root_tail') }) : null,
      h('table', { class: 'table', id: 'stor-preview-table' },
        h('thead', {}, h('tr', {}, ['dash.storage.prev_col_item', 'dash.storage.prev_col_action', 'dash.storage.prev_col_undo', 'dash.storage.prev_col_size', 'dash.storage.prev_col_note'].map((k) => h('th', { scope: 'col', text: PC.t(k) })))),
        h('tbody', {}, pv.items.slice(0, MAX_ROWS).map((p) => rowEl(p, byId)))),
      pv.items.length > MAX_ROWS ? h('p', { class: 'muted', text: PC.t('dash.storage.prev_more_rows', { n: pv.items.length - MAX_ROWS }) }) : null);
    $('stor-prev-root').hidden = !hasQuarantine;
    $('stor-prev-root').textContent = pv.needsRoot ? PC.t('dash.storage.prev_root') : PC.t('dash.storage.prev_root_change');
    $('stor-prev-go').textContent = pv.needsRoot ? PC.t('dash.storage.prev_go_root') : PC.t('dash.storage.prev_go');
  }

  async function open() {
    if (busy || PC.storScan.busy()) return;
    const chosen = PC.storItems.selected();
    if (chosen.length === 0) return;
    busy = true;
    note(PC.t('dash.storage.prev_making'), 'pending');
    try {
      const raw = await PC.bridge.call('storage.preview', { scan_id: PC.storItems.scanId(), item_ids: chosen.map((it) => it.id) }, LONG);
      pv = M.normPreview(raw);
      render();
      note('');
    } catch (e) {
      close();
      note(PC.t('dash.storage.prev_failed', { why: M.errText(e) }), 'failed');
    }
    busy = false;
  }

  /** 보관함 위치를 고른 뒤 미리보기를 다시 만든다(같은 드라이브 문구 · 이동식 경고가 새 위치에 맞게 바뀐다). */
  async function pickRoot() {
    const ok = await PC.storRoot.choose();
    if (ok) await open();
  }

  /** [R12-T6] 미리보기에 든 되돌릴 수 없는 항목(휴지통 · 충돌 덤프 — 처분 delete_irreversible) → 위험 경고 창의 행. */
  function riskItems() {
    const byId = itemsById();
    return pv.items.filter((p) => p.disposition === 'delete_irreversible').map((p) => {
      const it = byId.get(p.id);
      const recycle = !!(it && it.recycle);
      const tail = it ? M.splitPath(it.short || it.path).tail : String(p.id);
      return {
        key: String(p.id),
        name: recycle ? tt('tools.ui.storage.recycle_name', { drive: it.path }) : tt('tools.ui.storage.dump_name', { name: tail }),
        warn: tt(recycle ? 'tools.ui.storage.warn_recycle' : 'tools.ui.storage.warn_dump'),
        irreversible: true,
        risk_reasons: 'I',
      };
    });
  }

  function hasRecycle() {
    const byId = itemsById();
    return pv.items.some((p) => { const it = byId.get(p.id); return !!(it && it.recycle); });
  }

  /** 실행 거부 처리. 휴지통이 든 미리보기의 PREVIEW_EXPIRED 는 "휴지통 내용이 바뀌었습니다 — 다시 확인하세요"(M-8 — 실행 직전 재질의에서 늘었다). */
  async function refused(e, recycle) {
    if (e && e.code === 'PREVIEW_EXPIRED') {
      close();
      note((recycle ? tt('tools.ui.storage.recycle_expired') : M.errText(e)) + PC.t('dash.storage.prev_expired_tail'), 'failed');
    } else if (e && e.code === 'QUARANTINE_ROOT_REQUIRED') {
      note(M.errText(e), 'failed');
      await pickRoot();
    } else {
      note(PC.t('dash.storage.run_failed', { why: M.errText(e) }), 'failed');
    }
  }

  async function started(r) {
    const scanId = (r && r.scan_id) || PC.storItems.scanId();
    close();
    note('');
    PC.storResult.clear();
    await PC.storScan.track('execute', scanId);
  }

  async function run(dlg) {
    if (!pv) return;
    const token = pv.token;
    const recycle = hasRecycle();
    const risky = riskItems();
    if (risky.length > 0) {
      // [R12-T6] 확인 대화 뒤 위험 I 경고 창(F-35.3 · 03 §2.3) — 기본 [취소]. 취소면 본체 호출 0. [실행] 이면 경고 창 토큰을 받아 실행에 싣는다.
      dlg.close();
      try { await PC.wsText.ensure(); } catch (e) { /* 키 그대로 보인다 */ }
      const ans = await PC.wsWarn.ask({ kind: 'apply', locked: true, riskItems: risky, othersCount: 0 });
      if (!ans || ans.action !== 'run' || busy) return;
      busy = true;
      try {
        const risk = await PC.bridge.call('storage.confirm_risk', { token: token }, LONG);
        if (!risk || typeof risk.risk_token !== 'string') throw { code: 'INTERNAL', message: PC.t('dash.storage.m.risk_token_missing') };
        const r = await PC.bridge.call('storage.execute', { token: token, risk_token: risk.risk_token }, LONG);
        busy = false;
        await started(r);
      } catch (e) {
        busy = false;
        await refused(e, recycle);
      }
      return;
    }
    dlg.button('run').disabled = true;
    dlg.button('cancel').disabled = true;
    try {
      const r = await PC.bridge.call('storage.execute', { token: token }, LONG);
      dlg.close();
      await started(r);
    } catch (e) {
      dlg.close();
      await refused(e, recycle);
    }
  }

  /** 확인 대화: 항목 수 · 총 용량 · 되돌릴 수 없는 항목 수 + 해당하는 경고. */
  function confirmRun() {
    if (!pv) return;
    const t = pv.totals;
    const same = pv.items.some((p) => p.sameVolume === true);
    const cloud = countBy('online_only') > 0;
    const body = [
      h('p', { class: 'strong-line', text: PC.t('dash.storage.confirm_intro') }),
      h('ul', { class: 'plain-list', id: 'stor-confirm-sum' },
        h('li', { text: PC.t('dash.storage.confirm_items', { n: t.count }) }),
        h('li', { text: PC.t('dash.storage.confirm_bytes', { gb: M.size(t.bytes) }) }),
        h('li', { class: t.irreversible > 0 ? 'strong-line' : '', text: PC.t('dash.storage.irreversible_count', { n: t.irreversible }) + (t.irreversible > 0 ? PC.t('dash.storage.irreversible_tail') : ''),
          data: { irreversible: t.irreversible } })),
      same ? h('p', { class: 'warn-line flat', text: M.pickWarn(pv, M.WARN.sameDrive, T.SAME_DRIVE) }) : null,
      pv.vaultWarn.length > 0 ? h('p', { class: 'warn-line strong flat', text: M.pickWarn(pv, M.WARN.removable, T.REMOVABLE) }) : null,
      cloud ? h('p', { class: 'warn-line flat', text: M.pickWarn(pv, M.WARN.cloudChanging, T.CLOUD_CHANGING) }) : null,
    ];
    PC.storDialog.open({
      title: PC.t('dash.storage.confirm_title'), body: body,
      buttons: [
        { key: 'cancel', label: PC.t('dash.common.cancel'), onClick: (d) => d.close() },
        { key: 'run', label: t.irreversible > 0 ? PC.t('dash.storage.confirm_run_irreversible') : PC.t('dash.storage.confirm_run'), kind: t.irreversible > 0 ? 'danger' : 'primary',
          onClick: (d) => run(d) },
      ],
    });
  }

  function go() {
    if (!pv) return;
    if (pv.needsRoot) pickRoot();
    else confirmRun();
  }

  function start() {
    $('stor-prev-go').addEventListener('click', go);
    $('stor-prev-root').addEventListener('click', pickRoot);
    $('stor-prev-close').addEventListener('click', () => { close(); note(''); });
    PC.storScan.onChange((isBusy) => { $('stor-prev-go').disabled = isBusy; $('stor-prev-root').disabled = isBusy; });
    // 화면 언어가 바뀌면(SPEC-R13 D-1 · F-36.1) 열려 있는 미리보기를 지금 언어로 다시 그린다 — 같은 응답(토큰·항목)을 다시 쓴다, 본체 호출 0
    PC.t.onChange(() => { if (pv) render(); });
    // 항목 목록을 새 언어로 다시 읽으면(storage-items.js — 짧은 경로 앞머리 "프로필\" ↔ "Profile\") 경로 칸도 다시 그린다
    PC.storItems.onReload(() => { if (pv) render(); });
  }

  global.PC.storPreview = { start: start, open: open, close: close, note: note, isOpen: () => pv !== null };
})(window);
