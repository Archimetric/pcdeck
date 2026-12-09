'use strict';
/* 폴더 스캔 도구: [이 폴더를 규칙으로 저장](F-03.17, 사용자 규칙은 격리 이동만) · [WinDirStat 으로 열기](F-03.16, 설치가 감지된 때만).
   WinDirStat 은 번들하지 않는다 — 설치 감지는 본체가 알려 주고(storage.status 의 windirstat_installed), 감지되지 않으면 버튼이 DOM 에 없다. */
(function (global) {
  const PC = global.PC;
  const M = PC.storModel;
  const T = PC.storText;
  const h = PC.dom.h;
  const $ = (id) => document.getElementById(id);
  const RULE_CATEGORIES = ['work_folder', 'reacquirable', 'large_file'];
  let saving = false;
  let rootPath = null;

  function status(text, kind) {
    // 도구 줄이 숨어 있으면(폴더 스캔이 아닐 때 항목 줄의 단추) 결과 카드의 안내 줄에 쓴다
    const el = $('stor-folder-tools').hidden ? $('stor-result-note') : $('stor-tools-status');
    el.className = 'status ' + (kind || '');
    el.textContent = text || '';
  }

  async function saveRule() {
    const cat = $('stor-rule-cat').value;
    if (saving || !rootPath || RULE_CATEGORIES.indexOf(cat) < 0) return;
    saving = true;
    $('stor-rule-save').disabled = true;
    status(PC.t('dash.common.saving'));
    try {
      await PC.bridge.call('storage.rule_add', { path: rootPath, category: cat });
      status(PC.t('dash.storage.rule_saved', { cat: T.CATEGORY_LABEL[cat] }), 'applied');
    } catch (e) {
      status(PC.t('dash.storage.rule_failed', { why: M.errText(e) }), 'failed');
    }
    saving = false;
    $('stor-rule-save').disabled = false;
  }

  async function openWinDirStat(path) {
    try {
      const r = await PC.bridge.call('storage.open_windirstat', { path: path });
      status(r && r.launched === false ? PC.t('dash.storage.wds_failed') : '', r && r.launched === false ? 'failed' : '');
    } catch (e) {
      status(PC.t('dash.storage.wds_failed_why', { why: M.errText(e) }), 'failed');
    }
  }

  /** 폴더 스캔 결과를 보고 있을 때만 도구 줄을 보인다. ctx = { scope, rootPath }.
      다른 곳에서 시작한 폴더 스캔은 경로를 몰라 줄은 보이되 규칙 저장 · WinDirStat 은 쓸 수 없다(이유를 말해 준다). */
  function show(ctx) {
    const folder = !!ctx && ctx.scope === 'folder';
    rootPath = folder && ctx.rootPath ? ctx.rootPath : null;
    $('stor-folder-tools').hidden = !folder;
    $('stor-rule-save').disabled = folder && rootPath === null;
    status(folder && rootPath === null ? T.ROOT_UNKNOWN : '');
    PC.dom.fill($('stor-tools-wds'), rootPath !== null && PC.storScan.windirstat()
      ? h('button', { type: 'button', text: PC.t('dash.storage.wds_open'), on: { click: () => openWinDirStat(rootPath) } }) : null);
  }

  function start() {
    PC.dom.fill($('stor-rule-cat'), RULE_CATEGORIES.map((k) => h('option', { value: k, text: T.CATEGORY_LABEL[k] })));
    $('stor-rule-save').addEventListener('click', saveRule);
    // 화면 언어가 바뀌면 분류 고르기 칸·도구 줄 단추를 지금 언어로 다시 만든다(고른 분류는 그대로)
    PC.t.onChange(() => {
      const cur = $('stor-rule-cat').value;
      PC.dom.fill($('stor-rule-cat'), RULE_CATEGORIES.map((k) => h('option', { value: k, text: T.CATEGORY_LABEL[k] })));
      if (cur) $('stor-rule-cat').value = cur;
      if (!$('stor-folder-tools').hidden) PC.dom.fill($('stor-tools-wds'), rootPath !== null && PC.storScan.windirstat()
        ? h('button', { type: 'button', text: PC.t('dash.storage.wds_open'), on: { click: () => openWinDirStat(rootPath) } }) : null);
    });
  }

  global.PC.storTools = { start: start, show: show, openWinDirStat: openWinDirStat };
})(window);
