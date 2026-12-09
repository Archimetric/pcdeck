'use strict';
/* "Windows 설정" 탭 (R9-T4, F-24 · F-36) — 조각들을 이어 붙이고 탭이 보일 때마다 필요한 것만 새로 읽는다.
     winset-text.js     문구 표(i18n.table) · 문구 키 → 글자                  winset-model.js  응답 모양 검사 · 거르기 · 고를 수 있는가(순수)
     winset-ui.js       대화상자 · 등급 배지                                     winset-view.js   범주 줄 · 검색 · 항목 표
     winset-warn.js     위험 경고 창                                              winset-preview.js  미리보기 · 적용 흐름 · 결과 한 줄
     winset-history.js  설정 탭 변경 기록 칸                                      winset-lang.js   설정 탭 화면 언어 칸
     winset-drift.js    맨 위 "원래대로 돌아간 설정" 줄(R13 T-C — [다시 적용]·[무시])
   명령: i18n.table · winset.catalog · winset.status · winset.preview · winset.confirm_risk · winset.apply · winset.history · winset.revert ·
   winset.mark_revert_done · winset.drift_list · winset.drift_dismiss (본체 `ipc/winset.rs`). 주소 조각은 #winset. 처음 열면 아무것도 체크돼 있지 않다(F-24.2).
   표(카탈로그)를 먼저 그리고 상태 칸은 늦게 채운다(F-24.3). 모르는 응답 필드는 무시하고, 필요한 필드가 없으면 오류 한 줄을 보인다. */
(function (global) {
  const PC = global.PC;
  const M = PC.wsModel;
  const V = PC.wsView;
  const t = (key, params) => PC.wsText.t(key, params);
  const CATALOG_TTL_MS = 60000;

  const S = {
    items: [],
    catalogVersion: 0,
    statusMap: {},
    statusLoaded: false,
    loaded: false,
    filters: { category: null, query: '', tag: null, appliedOnly: false, hideRisk: false, hideUnavailable: false },
    picks: new Map(),
  };
  let catalogLang = '';
  let catalogAt = 0;
  let loadingCatalog = null;
  let statusSig = '';
  let built = false;
  let needRender = false;

  const call = (cmd, args) => PC.bridge.call(cmd, args);

  function showError(e) {
    V.showError(e ? PC.wsText.errorText(e) : '');
  }

  const cb = {
    onFilter: function (rebar) {
      if (rebar) V.renderBar(S);
      V.renderTable(S);
    },
    onToggle: function (item, on) {
      if (on) S.picks.set(item.key, item.value.kind === 'number' ? { number: item.value.min } : {});
      else S.picks.delete(item.key);
      PC.wsPreview.clearResult();
      if (item.value.kind === 'number') { V.renderTable(S); V.focusCheck(item.key); }
      PC.wsPreview.schedule(false);
    },
    onNumber: function () {
      PC.wsPreview.schedule(false);
    },
  };

  const controller = {
    onPicksChanged: function () { V.renderTable(S); },
    onApplied: function () {
      V.renderTable(S);
      reloadStatus();
      PC.wsHistory.refresh();
    },
  };

  /** 틀부터 다시 지을 때(처음·언어가 바뀐 뒤). 고른 항목·필터는 S 에 그대로 있다. */
  function paintAll() {
    const root = document.getElementById('ws-root');
    if (!root) return;
    built = true;
    V.build(root, S, cb);
    PC.wsPreview.attach(V.previewHost(), S, controller);
    PC.wsDrift.attach(V.driftHost(), controller.onApplied);
    V.renderBar(S);
    V.renderTable(S);
    const tab = document.getElementById('tab-winset');
    if (tab) tab.textContent = t('winset.ui.tab');
  }

  /** 카탈로그(현재 언어 문구 + 등급·조건 판정, 값 없음). 언어가 같고 60초 안이면 다시 받지 않는다. */
  async function ensureCatalog(force) {
    await PC.wsText.ensure();
    const lang = PC.wsText.lang();
    if (!force && S.loaded && lang === catalogLang && Date.now() - catalogAt < CATALOG_TTL_MS) return S.items;
    if (!loadingCatalog) {
      loadingCatalog = (async () => {
        const r = M.checkCatalog(await call('winset.catalog'));
        S.items = r.items;
        S.catalogVersion = r.catalog_version;
        S.loaded = true;
        catalogLang = lang;
        catalogAt = Date.now();
        needRender = true;
        return S.items;
      })().finally(() => { loadingCatalog = null; });
    }
    return loadingCatalog;
  }

  /** 상태 칸 — 실제 값을 다시 읽어 온다(F-24.3). 바뀐 것이 있을 때만 표를 다시 그린다. */
  async function reloadStatus() {
    try {
      const r = M.checkStatus(await call('winset.status'));
      const sig = JSON.stringify(r.statuses);
      const first = !S.statusLoaded;
      S.statusMap = {};
      r.statuses.forEach((s) => { S.statusMap[s.key] = s; });
      S.statusLoaded = true;
      if (first || sig !== statusSig) { statusSig = sig; V.renderBar(S); V.renderTable(S); }
      showError(null);
    } catch (e) {
      showError(e);
    }
  }

  /** 탭이 보일 때마다(전환 · 5초 주기). 바뀐 언어는 문구 표 구독자가 처리한다. */
  async function refresh() {
    try {
      await PC.wsText.ensure();
      await ensureCatalog(false);
      // 5초마다 표를 다시 그리면 입력·키보드 초점을 잃는다 — 카탈로그를 새로 받았을 때만 그린다(상태는 바뀐 것이 있을 때만 `reloadStatus` 가 그린다)
      if (needRender) { needRender = false; V.renderBar(S); V.renderTable(S); }
      showError(null);
      await reloadStatus();
      await PC.wsDrift.refresh();
    } catch (e) {
      if (!built) paintAll();
      showError(e);
    }
  }

  function onLanguage() {
    // 언어가 바뀌었다 — 옛 언어 이름이 새 문구와 섞여 보이지 않게 표를 비우고 다시 읽는다
    S.items = [];
    S.loaded = false;
    S.statusLoaded = false;
    statusSig = '';
    catalogLang = '';
    needRender = false;
    paintAll();
    refresh();
  }

  function start() {
    PC.wsText.onChange(onLanguage);
    PC.wsHistory.start();
    PC.wsLang.start();
  }

  global.PC.winset = {
    start: start, refresh: refresh, ensureCatalog: ensureCatalog, reloadStatus: reloadStatus, items: () => S.items,
  };
})(window);
