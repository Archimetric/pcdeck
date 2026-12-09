'use strict';
/* 일괄 최적화 탭 (R2c-T3b, F-18): ② 에서 닫을 프로그램 고르기(optimize-list.js) · 보호 목록 보기(optimize-info.js + 사용자 항목은
   modes-protect.js 의 같은 "더하기" 흐름) · 실행 기록(optimize-info.js).
   **이 화면은 일괄 최적화를 실행하지 않는다**(F-18.9 수동 전용, 실행은 막대 패널): 부르는 명령은 optimize.heavy_list ·
   optimize.heavy_save · optimize.protected_list · optimize.runs · optimize.preview(읽기) 뿐이다 — 본체의 다리도 실행 명령은 거부한다. */
(function (global) {
  const PC = global.PC;
  const I = PC.modesInfo;
  const L = PC.optList;
  const t = (key, params) => PC.t('dash.optimize.' + key, params);
  const $ = (id) => document.getElementById(id);
  const LONG = 20000;
  /** 다시 읽기 주기 — 저장하지 않은 체크가 없을 때만 목록을 새로 읽는다(5초마다 읽으면 느리고 체크가 깜박인다). */
  const STALE_MS = 60000;
  const DEFAULT_RECHECK_SEC = 300;

  let loading = false;
  let loadedAt = 0;
  let ever = false;
  let recheckSec = DEFAULT_RECHECK_SEC;
  let total = null;
  let lastPresentation = null;

  /** 발표 모드(F-01.15)는 diagnostics.capabilities 가 알려 준다. 바뀌었으면 true. */
  async function readPresentation() {
    try {
      const d = await PC.bridge.call('diagnostics.capabilities');
      I.setPresentation(!!d.runtime.presentation_active);
    } catch (e) {
      // 못 읽으면 이전 값 그대로
    }
    $('opt-presentation').hidden = !I.isPresentation();
    const changed = lastPresentation !== null && lastPresentation !== I.isPresentation();
    lastPresentation = I.isPresentation();
    return changed;
  }

  async function readRecheckSec() {
    try {
      const r = await PC.bridge.call('config.get', { keys: ['optimize_trim_recheck_sec'] });
      const n = parseInt(r.entries[0].value, 10);
      if (n > 0) recheckSec = n;
    } catch (e) {
      recheckSec = DEFAULT_RECHECK_SEC;
    }
  }

  /** optimize.runs 응답 하나로 그린다: 전체 물리 메모리는 그 응답의 total_phys_bytes(응답 시점 값 — 본체 주석의 한계 참고).
      못 읽었으면(null) 이전 값을 쓰지 않고 "사용 중 메모리" 칸을 비운다. */
  function showRuns(resp) {
    total = typeof resp.total_phys_bytes === 'number' ? resp.total_phys_bytes : null;
    PC.optInfo.renderRuns(resp.runs, { total: total, recheckSec: recheckSec, nowMs: Date.now() });
  }

  async function loadRuns() {
    try {
      showRuns(await PC.bridge.call('optimize.runs', { limit: 20 }, LONG));
    } catch (e) {
      PC.dom.fill($('opt-runs-body'), PC.dom.h('tr', {}, PC.dom.h('td', { colspan: 7, class: 'status failed', text: t('runs_failed', { why: I.errText(e) }) })));
    }
  }

  async function loadProtected() {
    try {
      PC.optInfo.renderProtected(await PC.bridge.call('optimize.protected_list', null, LONG));
    } catch (e) {
      PC.dom.fill($('opt-prot-body'), PC.dom.h('p', { class: 'status failed', text: t('prot_failed', { why: I.errText(e) }) }));
    }
  }

  /** 목록·보호 목록·기록을 본체에서 새로 읽어 그린다. notice = 저장 직후 상태 줄 안내. */
  async function loadAll(notice) {
    if (loading) return;
    loading = true;
    $('opt-load').textContent = PC.t('dash.cand.reading');
    try {
      await readPresentation();
      await readRecheckSec();
      const [list, prot, runs] = await Promise.allSettled([
        PC.bridge.call('optimize.heavy_list', null, LONG),
        PC.bridge.call('optimize.protected_list', null, LONG),
        PC.bridge.call('optimize.runs', { limit: 20 }, LONG),
      ]);
      // 읽기 전용 미리보기: 지금 메모리와 저장한 목록의 예상 확보 커밋(실행하지 않는다). 기록 표는 이 값에 기대지 않는다.
      let preview = null;
      if (list.status === 'fulfilled') {
        try {
          preview = await PC.bridge.call('optimize.preview', { step: 'close' }, LONG);
        } catch (e) {
          preview = null;
        }
      }
      if (list.status === 'fulfilled') {
        L.render(list.value, preview, notice);
        L.renderNow(preview);
        ever = true;
        loadedAt = Date.now();
      } else {
        L.failed(PC.t('dash.cand.read_failed', { why: I.errText(list.reason) }));
      }
      if (prot.status === 'fulfilled') PC.optInfo.renderProtected(prot.value);
      else PC.dom.fill($('opt-prot-body'), PC.dom.h('p', { class: 'status failed', text: t('prot_failed', { why: I.errText(prot.reason) }) }));
      if (runs.status === 'fulfilled') showRuns(runs.value);
      else PC.dom.fill($('opt-runs-body'), PC.dom.h('tr', {}, PC.dom.h('td', { colspan: 7, class: 'status failed', text: t('runs_failed', { why: I.errText(runs.reason) }) })));
      await PC.modesProtect.refresh();
    } finally {
      loading = false;
    }
  }

  /** 탭이 보일 때마다(전환·5초 주기) 불린다: 처음과 오래된 목록은 전체를, 그 밖에는 실행 기록만 새로 읽는다. */
  async function refresh() {
    await PC.t.ready().catch(() => {});
    if (loading || L.isBusy()) return;
    const stale = !ever || (!L.isDirty() && Date.now() - loadedAt > STALE_MS);
    if (stale) {
      await loadAll();
      return;
    }
    if (await readPresentation()) {
      L.rerender();
      await PC.modesProtect.refresh();
    }
    await loadRuns();
  }

  function start() {
    L.start((notice) => loadAll(notice), () => loadAll());
    // 화면 언어가 바뀌면(R13 T-F 5) 받아 둔 응답으로 먼저 다시 그린 뒤(optimize-list.js · optimize-info.js 의 onChange) 본체에서 새 언어로 다시 읽는다 — 보호 목록의
    // 안내·행동 줄·분류 이름과 후보 줄의 이유 문구는 응답 글자라 코드 칸이 없다. 저장하지 않은 체크는 L.render 가 그대로 남긴다
    PC.t.onChange(() => { if (ever) loadAll(); });
    // 사용자 보호 목록이 바뀌면 보호 보기와(저장하지 않은 체크가 없다면) 후보 목록을 다시 읽는다
    PC.modesProtect.attach(
      { name: 'opt-prot-name', add: 'opt-prot-add', status: 'opt-prot-status', extra: 'opt-prot-extra' },
      () => {
        loadProtected();
        if (!L.isDirty()) loadAll();
      });
  }

  global.PC.optimize = { refresh: refresh, start: start };
})(window);
