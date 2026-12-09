'use strict';
/* 격리 보관함 위치 고르기 (F-03.12 · F-D5 · F-D21).
   - 후보는 본체가 준다(quarantine.roots): 다른 **고정** 드라이브가 추천, 원본과 같은 드라이브는 경고, 이동식 · USB 로 연결된 드라이브는 목록에는
     있지만 추천하지 않고 "이 드라이브를 분리하면 복원할 수 없습니다" 확인을 받아야 고를 수 있다(config.set 의 confirm_removable).
   - 아무 것도 미리 고르지 않는다. 위치는 설정 quarantine_root 로만 바꾸며, 금지 위치면 본체가 거부하고 이유를 준다. */
(function (global) {
  const PC = global.PC;
  const M = PC.storModel;
  const T = PC.storText;
  const h = PC.dom.h;
  const VAULT_DIR = 'pcdeck-quarantine';

  const isRemovable = (c) => T.REMOVABLE_KINDS.indexOf(c.kind) >= 0;

  function targetPath(c) {
    return c.suggested_path || (String(c.mount).replace(/[\\/]+$/, '') + '\\' + VAULT_DIR);
  }

  function candidateEl(c, idx, onPick) {
    const id = 'stor-root-' + idx;
    const radio = h('input', { type: 'radio', name: 'stor-root', id: id, value: String(idx), 'aria-describedby': id + '-d',
      on: { change: () => onPick(idx) } });
    const free = typeof c.free_bytes === 'number' ? PC.t('dash.storage.root_free', { gb: M.size(c.free_bytes) }) : '';
    const warns = PC.t.pickList(c, 'warn');
    const lines = [];
    if (c.same_as_profile) lines.push(h('p', { class: 'warn-line', text: PC.t('dash.storage.root_same_prefix') + T.SAME_DRIVE }));
    if (isRemovable(c)) lines.push(h('p', { class: 'warn-line strong', text: T.REMOVABLE }));
    // 이동식·같은 드라이브 경고는 위에서 화면 글자로 이미 보였다 — 본체 경고 중 그 두 코드는 빼고 나머지만(코드 = 응답 warn_codes, 같은 자리)
    const codes = M.codeList(c, 'warn_codes');
    warns.filter((w, i) => codes[i] !== M.WARN.removable && codes[i] !== M.WARN.sameDrive).forEach((w) => lines.push(h('p', { class: 'warn-line', text: w })));
    return h('li', { class: 'cand-row', data: { mount: c.mount } },
      h('label', { class: 'cand-main', for: id }, radio, h('span', { class: 'cand-name', text: c.mount }),
        h('span', { class: 'cand-meta', text: (T.KIND_LABEL[c.kind] || PC.t('dash.storage.kind.other')) + free }),
        c.recommended ? h('span', { class: 'tag live', text: PC.t('dash.storage.root_recommended') }) : null),
      h('p', { class: 'cand-desc', id: id + '-d', text: PC.t('dash.storage.root_folder', { path: targetPath(c) }) }), lines);
  }

  /** 대화상자를 열어 위치를 고르게 한다. 정해지면 true, 취소하거나 닫으면 false. */
  async function choose() {
    let data;
    try {
      data = await PC.bridge.call('quarantine.roots');
    } catch (e) {
      PC.storPreview.note(PC.t('dash.storage.root_read_failed', { why: M.errText(e) }), 'failed');
      return false;
    }
    const list = M.arr(M.first(data, ['candidates', 'roots', 'drives']) || (Array.isArray(data) ? data : []));
    const nowRoot = M.first(data, ['current', 'quarantine_root', 'current_root']);
    return new Promise((resolve) => {
      let picked = -1;
      let sure = false;
      let done = false;
      const statusEl = h('p', { class: 'status', role: 'status', 'aria-live': 'polite' });
      const sureBox = h('input', { type: 'checkbox', id: 'stor-root-sure', on: { change: (ev) => { sure = ev.target.checked; sync(); } } });
      const sureRow = h('label', { class: 'check', for: 'stor-root-sure', hidden: true }, sureBox,
        h('span', { text: PC.t('dash.storage.root_sure', { warn: T.REMOVABLE }) }));
      const body = [
        h('p', { text: PC.t('dash.storage.root_intro') }),
        M.rootValue(nowRoot) ? h('p', { class: 'hint', text: PC.t('dash.storage.root_current', { path: M.rootValue(nowRoot) }) }) : null,
        list.length === 0 ? h('p', { class: 'note warn', text: PC.t('dash.storage.root_none') })
          : h('ul', { class: 'cand-list', role: 'radiogroup', 'aria-label': PC.t('dash.storage.root_drives') }, list.map((c, i) => candidateEl(c, i, (n) => {
            picked = n;
            sure = false;
            sureBox.checked = false;
            sureRow.hidden = !isRemovable(list[n]);
            sync();
          }))),
        sureRow, statusEl,
      ];
      const dlg = PC.storDialog.open({
        title: PC.t('dash.storage.root_title'), body: body,
        buttons: [
          { key: 'cancel', label: PC.t('dash.common.cancel'), onClick: (d) => d.close() },
          { key: 'ok', label: PC.t('dash.storage.root_ok'), kind: 'primary', disabled: true, onClick: () => apply() },
        ],
        onClose: () => { if (!done) { done = true; resolve(false); } },
      });
      function sync() {
        const ok = picked >= 0 && (!isRemovable(list[picked]) || sure);
        dlg.button('ok').disabled = !ok;
      }
      async function apply() {
        const c = list[picked];
        dlg.button('ok').disabled = true;
        statusEl.className = 'status pending';
        statusEl.textContent = PC.t('dash.common.saving');
        const args = { key: 'quarantine_root', value: targetPath(c) };
        if (isRemovable(c)) args.confirm_removable = true;
        try {
          await PC.bridge.call('config.set', args, 20000);
          done = true;
          dlg.close();
          resolve(true);
        } catch (e) {
          statusEl.className = 'status failed';
          statusEl.textContent = PC.t('dash.storage.root_failed', { why: M.errText(e) });
          sync();
        }
      }
    });
  }

  global.PC.storRoot = { choose: choose };
})(window);
