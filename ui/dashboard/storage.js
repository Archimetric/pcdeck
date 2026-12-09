'use strict';
/* "저장공간" 탭 (R3-T5, F-03): 조각들을 이어 붙이고 탭이 보일 때마다 필요한 것만 새로 읽는다.
     storage-scan.js   스캔 시작 · 진행 · 취소 · 작업 상태(F-03.1 · F-03.18)
     storage-items.js  분류 표 7종 + 항목 목록 + 체크(F-03.2 · F-03.5)       storage-tools.js  규칙 저장 · WinDirStat(F-03.16~17)
     storage-preview.js  미리보기 · 확인 대화 · 실행(F-03.4 · F-03.6)       storage-root.js  보관함 위치(F-03.12)
     storage-result.js  실행 결과                                          quarantine*.js  격리 보관함(F-03.8~11 · F-03.20)
     cloud.js  클라우드 카드(F-03.13~15)
   명령 이름과 필드는 MASTERPLAN-R3 D-10 표. 주소 조각은 #storage. */
(function (global) {
  const PC = global.PC;
  const M = PC.storModel;
  const $ = (id) => document.getElementById(id);
  const SLOW_MS = 60000;

  let slowAt = 0;
  let trendAsked = false;
  let lastTrend = null;

  /** F-03.19: 저장공간 탭 맨 위 "지난 7일 -38.0GB" (시스템 드라이브 여유 공간의 변화). */
  function setTrend(trend) {
    const text = M.trendText(trend);
    lastTrend = trend;
    $('stor-trend').textContent = text === null ? PC.t('dash.storage.trend_unknown') : text;
  }

  /** 스캔 전에도 맨 위 줄이 보이게, 스캔 번호 0(= 가장 최근 스캔) 으로 추세만 묻는다. */
  async function readTrend() {
    try {
      const r = await PC.bridge.call('storage.items', { scan_id: 0, offset: 0, limit: 1 });
      setTrend(r && r.disk_trend);
    } catch (e) {
      if (!trendAsked) setTrend(null);
    }
    trendAsked = true;
  }

  function slowReload() {
    slowAt = Date.now();
    readTrend();
    PC.quarantine.reload();
  }

  /** 탭이 보일 때마다(전환 · 5초 주기): 작업 상태와 클라우드는 늘, 보관함 목록 · 추세는 60초가 지났을 때만 새로 읽는다. */
  function refresh() {
    PC.storScan.readStatus();
    PC.cloud.reload();
    if (PC.storDialog.isOpen()) return;
    if (slowAt === 0 || Date.now() - slowAt > SLOW_MS) slowReload();
  }

  function start() {
    // 화면 언어가 바뀌면(SPEC-R13 D-1) 맨 위 한 줄을 지금 언어로 다시 쓴다 — 본체 호출 0
    PC.t.onChange(() => { if (trendAsked) setTrend(lastTrend); });
    PC.storScan.start();
    PC.storItems.start();
    PC.storTools.start();
    PC.storPreview.start();
    PC.storResult.start();
    PC.quarantine.start();
    PC.cloud.start();
    PC.cloud.reload(); // 설정 탭의 클라우드 한 줄(F-03.13)이 처음부터 맞게
  }

  global.PC.storage = { start: start, refresh: refresh, setTrend: setTrend };
})(window);
