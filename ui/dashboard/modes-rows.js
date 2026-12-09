'use strict';
/* 작업 모드 편집 — 닫을 프로그램 후보의 모델과 한 줄 그리기.

   규칙 (F-02.1·F-02.2·F-02.18, 결재 F-D19 "제안 목록만, 체크는 직접"):
   - 어떤 행도 미리 체크하지 않는다. 체크된 행은 사용자가 직접 고른 것이거나 이 모드에 이미 저장돼 있던 것뿐이다.
   - 한꺼번에 체크해 주는 일괄 단추는 만들지 않는다.
   - 보호 목록에 속한 프로그램은 후보에 나타나지 않는다(이름 없이 개수만). 단, 회의·녹음 중이라 이번에만 빠지는
     프로그램은 이유와 함께 보여 준다(조용히 빠지지 않는다 — 03 §3.3.1 브라우저 주의).
   - 닫기 행마다 "닫으면 저장하지 않은 작업이 사라질 수 있습니다" (저장 확인을 물을 수 있는 프로그램은 더 강하게). */
(function (global) {
  const PC = global.PC;
  const F = PC.format;
  const I = PC.modesInfo;
  const h = PC.dom.h;
  const t = (key, params) => PC.t('dash.modes.' + key, params);
  const STARTER_COUNT = 5;
  let serial = 0;

  const key = (exe) => String(exe).toLowerCase();

  function blankRow(exe) {
    return {
      key: key(exe), exe: exe, count: 0, commit: 0, running: false, skip: null, saved: null, selected: false,
      action: 'close_app', restore: 'relaunch', manual: false, note: null, starter: false,
    };
  }

  /** 후보(modes.candidates)와 저장된 모드(preset, 없으면 새 모드)에서 행 목록을 만든다.
      반환: { rows, hiddenProtected(개수), protectedKeys(지금 실행 중인 보호 프로그램의 키) } */
  function build(candidates, preset, isNew) {
    const rows = [];
    const protectedKeys = new Set();
    let hidden = 0;
    candidates.forEach((c) => {
      const r = blankRow(c.exe_name);
      r.count = c.process_count;
      r.commit = c.commit_bytes;
      r.running = true;
      if (c.protected) {
        protectedKeys.add(r.key);
        r.skipCode = c.protected;
        r.skip = I.skipReason(c.protected);
        if (r.skip === null) {
          hidden += 1;
          return;
        }
      }
      rows.push(r);
    });
    if (preset) {
      preset.items.forEach((it) => {
        let r = rows.find((x) => x.key === key(it.exe_name));
        if (!r) {
          r = blankRow(it.exe_name);
          if (protectedKeys.has(r.key)) {
            r.noteKind = 'protected';
            r.note = t('row_protected_note');
          }
          rows.push(r);
        }
        if (r.skip) {
          r.noteKind = 'skip';
          r.note = r.skip;
        }
        r.saved = it;
        r.selected = true;
        r.action = it.item_type;
        r.restore = it.restore_policy;
      });
    }
    if (isNew) {
      rows.filter((r) => r.running && r.skip === null).slice(0, STARTER_COUNT).forEach((r) => { r.starter = true; });
    }
    return { rows: rows, hiddenProtected: hidden, protectedKeys: protectedKeys };
  }

  /** 언어가 바뀐 뒤 행에 붙여 둔 글자(건너뛰는 이유·보호 안내)를 지금 언어로 다시 만든다 — 행의 나머지(고른 것·값)는 그대로. */
  function refreshTexts(rows) {
    rows.forEach((r) => {
      if (r.skipCode) r.skip = I.skipReason(r.skipCode);
      if (r.noteKind === 'protected') r.note = t('row_protected_note');
      else if (r.noteKind === 'skip') r.note = r.skip;
    });
  }

  /** 이미 고른 행(선택·동작·복원 정책·직접 추가)을 새로 불러온 행 목록에 합친다. */
  function merge(fresh, old) {
    old.filter((r) => r.selected || r.manual).forEach((o) => {
      const i = fresh.findIndex((f) => f.key === o.key);
      if (i < 0) {
        fresh.push(o);
        return;
      }
      const f = fresh[i];
      f.selected = o.selected;
      f.action = o.action;
      f.restore = o.restore;
      f.saved = o.saved;
      f.manual = o.manual;
      f.note = o.note;
      f.noteKind = o.noteKind;
    });
    return fresh;
  }

  function select(id, label, value, options, onChange) {
    const el = h('select', { id: id, 'aria-label': label },
      Object.keys(options).map((k) => h('option', { value: k, text: options[k] })));
    el.value = value;
    el.addEventListener('change', () => onChange(el.value));
    return el;
  }

  /** 한 줄. onToggle(row) 는 체크가 바뀔 때(그리기 쪽이 발표 모드 잠금을 다시 건다). */
  function rowEl(r, onToggle) {
    serial += 1;
    const id = 'cand-' + serial;
    const check = h('input', { type: 'checkbox', id: id, class: 'cand-check', checked: r.selected, 'aria-describedby': id + '-d' });
    const restoreBox = h('label', { class: 'inline', for: id + '-r', hidden: r.action !== 'close_app' }, t('after_close') + ' ',
      select(id + '-r', t('restore_label'), r.restore, I.restoreOptions(), (v) => { r.restore = v; }));
    const actionSel = select(id + '-a', t('action_label'), r.action, { close_app: I.actionText('close_app'), throttle_app: I.actionText('throttle_app') }, (v) => {
      r.action = v;
      restoreBox.hidden = v !== 'close_app';
    });
    const controls = h('div', { class: 'cand-controls', hidden: !r.selected },
      h('label', { class: 'inline', for: id + '-a' }, t('action_short') + ' '), actionSel, restoreBox);
    check.addEventListener('change', () => {
      r.selected = check.checked;
      controls.hidden = !check.checked;
      onToggle(r);
    });
    const meta = r.running ? PC.t(r.count === 1 ? 'dash.cand.meta_one' : 'dash.cand.meta', { n: r.count, gb: F.fmtGb(r.commit) }) : PC.t('dash.cand.not_running');
    const warn = I.warningFor(r.exe);
    return h('li', { class: 'cand-row', data: { exe: r.exe } },
      h('label', { class: 'cand-main', for: id }, check, h('span', { class: 'cand-name', text: I.show(r.exe) }),
        h('span', { class: 'cand-meta', text: meta })),
      h('p', { class: 'cand-desc', id: id + '-d', text: I.describe(r.exe, r.count) }),
      h('p', { class: 'warn-line' + (warn === I.warnUnsaved() ? '' : ' strong'), text: PC.t('dash.cand.warn_prefix', { text: warn }) }),
      I.isBrowser(r.exe) ? h('p', { class: 'warn-line', text: PC.t('dash.cand.warn_prefix', { text: I.warnBrowser() }) }) : null,
      r.note ? h('p', { class: 'warn-line strong', role: 'alert', text: r.note }) : null,
      controls);
  }

  /** 이번에는 건너뛰는 프로그램 (체크 상자 없음 — 고를 수 없다). */
  function skippedEl(r) {
    return h('li', { class: 'cand-row skipped', data: { exe: r.exe } },
      h('span', { class: 'cand-name', text: I.show(r.exe) }),
      h('p', { class: 'cand-desc', text: r.skip }));
  }

  global.PC.modesRows = { STARTER_COUNT, key, blankRow, build, merge, refreshTexts, rowEl, skippedEl };
})(window);
