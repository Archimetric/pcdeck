'use strict';
/* 스캔 시작 · 진행 · 취소, 그리고 작업 상태(storage.status) 읽기.
   F-03.18: 스캔 · 정리 실행 · 복원 · 영구 삭제 · 온라인 전용 적용 · 점검은 한 번에 하나다. 이 화면은 그 잠금을 **본체 상태를 읽어서만**
   안다(storage.status) — 화면 쪽에 따로 잠그지 않는다. 읽기가 연달아 실패하면 화면의 "작업 중" 표시를 스스로 푼다(막다른 길 없음). */
(function (global) {
  const PC = global.PC;
  const M = PC.storModel;
  const T = PC.storText;
  const $ = (id) => document.getElementById(id);
  const POLL_MS = 1000;
  const MAX_READ_FAILS = 3;
  const CANCELABLE = ['scan', 'execute', 'cloud_apply'];

  let job = null; // 마지막으로 읽은 storage.status (작업이 없으면 null)
  let pending = null; // 이 화면이 시작한 작업 { kind, scanId } — 너무 빨리 끝나도 끝난 것을 놓치지 않는다
  let timer = null;
  let fails = 0;
  let cancelAsked = false;
  let starting = false;
  let lastScanId = null;
  let scanCtx = null; // 이 화면이 시작한 마지막 스캔 { scanId, scope, rootPath } — 다른 곳에서 시작한 스캔의 종류 · 경로는 모른다
  let windirstat = false;
  let lastSig = null;
  const listeners = [];

  function setStatus(text, kind) {
    const el = $('stor-scan-status');
    el.className = 'status ' + (kind || '');
    el.textContent = text || '';
  }

  function busy() {
    return job !== null || pending !== null || starting;
  }

  function currentKind() {
    return job ? job.job : (pending ? pending.kind : null);
  }

  function progressText() {
    if (!job) return pending ? (T.JOB_ING[pending.kind] || PC.t('dash.storage.job_ing.other')) : '';
    if (job.job === 'scan') {
      let t = PC.t('dash.storage.scan_progress', { n: M.num(job.item_count, 0), gb: M.size(M.num(job.bytes_seen, 0)) });
      if (scanCtx && scanCtx.scanId === job.scan_id && scanCtx.scope === 'profile_large') t += ' — ' + T.LARGE_SCAN_NOTE;
      if (job.truncated) t += ' · ' + T.TRUNCATED;
      return t;
    }
    return T.JOB_ING[job.job] || PC.t('dash.storage.job_ing.other');
  }

  function render() {
    const kind = currentKind();
    $('stor-progress').textContent = busy() ? progressText() : '';
    $('stor-cancel').hidden = !(kind && CANCELABLE.indexOf(kind) >= 0);
    const note = $('stor-busy');
    note.hidden = !busy();
    note.textContent = busy() ? PC.t('dash.storage.busy_note', { job: T.JOB_LABEL[kind] || PC.t('dash.storage.job.other') }) : '';
    ['stor-scan-rules', 'stor-scan-large', 'stor-scan-folder', 'stor-folder-go'].forEach((id) => { $(id).disabled = busy(); });
    // 매초 읽는 진행 값이 아니라 "작업 중인가 · 무슨 작업인가" 가 바뀔 때만 다른 조각에 알린다(목록을 매초 다시 그리지 않게)
    const sig = String(busy()) + ':' + kind;
    if (sig !== lastSig) {
      lastSig = sig;
      listeners.forEach((fn) => fn(busy(), kind));
    }
  }

  function schedule() {
    if (timer) return;
    timer = setTimeout(() => { timer = null; readStatus(); }, POLL_MS);
  }

  /** 이 화면이 시작한 스캔이면 그 종류 · 경로, 아니면 빈 값(종류는 storage.items 의 scan.scope 가 알려 준다). */
  function ctxFor(scanId) {
    return scanCtx && scanCtx.scanId === scanId ? { scope: scanCtx.scope, rootPath: scanCtx.rootPath } : {};
  }

  /** 다른 스캔 결과로 바꾸기 전에, 이전 스캔에 묶인 미리보기 · 실행 결과를 치운다. */
  function dropOld() {
    PC.storPreview.close();
    PC.storResult.clear();
  }

  function showScan(scanId) {
    dropOld();
    return PC.storItems.loadScan(scanId, ctxFor(scanId));
  }

  /** 작업이 끝난 뒤 그 작업에 맞는 화면을 새로 읽는다. last = 끝난 직후 storage.status 의 last (스캔이 취소 · 실패로 끝났는지 안다). */
  function finish(p, last) {
    pending = null;
    const asked = cancelAsked;
    cancelAsked = false;
    render();
    if (p.kind === 'scan') {
      const outcome = last && last.job === 'scan' && last.scan_id === p.scanId ? last.outcome : 'done';
      if (asked || outcome === 'cancelled') {
        dropOld();
        PC.storItems.clear();
        setStatus(T.SCAN_CANCELLED, 'pending');
      } else if (outcome !== 'done') {
        dropOld();
        PC.storItems.clear();
        const why = PC.t.pick(last, 'message');
        setStatus(why ? PC.t('dash.storage.m.scan_failed_why', { why: why }) : T.SCAN_FAILED, 'failed');
      } else if (p.scanId) {
        showScan(p.scanId);
      }
    } else if (p.kind === 'execute') {
      // [R12-T6] 끝난 실행의 요약(storage.status last.exec — 휴지통 남은 크기·쓰는 중이라 건너뛴 수)도 결과 화면에 넘긴다
      PC.storResult.show(p.scanId || lastScanId, last && last.job === 'execute' ? last.exec : null);
      PC.quarantine.reload();
    } else if (p.kind === 'cloud_apply') {
      PC.cloud.reload();
    } else {
      PC.quarantine.reload();
    }
  }

  function apply(st) {
    const prev = job;
    job = st && st.job ? st : null;
    if (st && typeof st.windirstat_installed === 'boolean') windirstat = st.windirstat_installed;
    if (job && job.scan_id) lastScanId = job.scan_id;
    fails = 0;
    render();
    if (job) {
      schedule();
      return;
    }
    const last = st && st.last ? st.last : null;
    if (pending) finish(pending, last);
    else if (prev) finish({ kind: prev.job, scanId: prev.scan_id || lastScanId }, last);
    else adoptLast(last);
  }

  /** 이 화면이 모르는 새로 끝난 스캔(다리 · 다른 창에서 시작했거나, 스캔 도중 대시보드를 닫았다 다시 연 경우)을 따라잡는다.
      지금 화면에 없는 스캔이 정상으로 끝났을 때만(취소 · 실패는 보이지 않는다). 진행 중인 스캔은 job 으로 이미 따라간다. */
  function adoptLast(last) {
    if (!last || last.job !== 'scan' || last.outcome !== 'done' || !last.scan_id) return;
    if (busy() || PC.storDialog.isOpen() || PC.storItems.scanId() === last.scan_id) return;
    lastScanId = last.scan_id;
    showScan(last.scan_id);
  }

  async function readStatus() {
    try {
      apply(await PC.bridge.call('storage.status'));
    } catch (e) {
      fails += 1;
      if (fails >= MAX_READ_FAILS && (job || pending)) {
        job = null;
        pending = null;
        fails = 0;
        render();
        setStatus(PC.t('dash.storage.status_read_failed', { why: M.errText(e) }), 'failed');
        return;
      }
      if (job || pending) schedule();
    }
  }

  /** 이 화면이 시작한 작업(정리 실행 · 복원 · 비우기 · 온라인 전용 적용)을 끝까지 따라간다. */
  function track(kind, scanId) {
    pending = { kind: kind, scanId: scanId || null };
    if (scanId) lastScanId = scanId;
    render();
    return readStatus();
  }

  async function startScan(which, folder) {
    if (busy()) return;
    const args = { scope: which };
    if (which === 'folder') {
      const p = (folder || '').trim();
      if (p === '') {
        setStatus(PC.t('dash.storage.folder_needed'), 'failed');
        return;
      }
      args.root_path = p;
    }
    setStatus('');
    starting = true;
    render();
    try {
      const r = await PC.bridge.call('storage.scan', args, 20000);
      starting = false;
      scanCtx = { scanId: r.scan_id, scope: which, rootPath: args.root_path || null };
      cancelAsked = false;
      PC.storItems.clear();
      PC.storPreview.close();
      PC.storResult.clear();
      await track('scan', r.scan_id);
    } catch (e) {
      starting = false;
      render();
      setStatus(M.errText(e), 'failed');
      if (e && e.code === 'BUSY') readStatus();
    }
  }

  async function cancel() {
    cancelAsked = true;
    try {
      await PC.bridge.call('storage.cancel');
    } catch (e) {
      cancelAsked = false;
      setStatus(PC.t('dash.storage.cancel_failed', { why: M.errText(e) }), 'failed');
    }
  }

  function start() {
    $('stor-scan-rules').addEventListener('click', () => startScan('rules'));
    $('stor-scan-large').addEventListener('click', () => startScan('profile_large'));
    $('stor-scan-folder').addEventListener('click', () => {
      const row = $('stor-folder-row');
      row.hidden = !row.hidden;
      if (!row.hidden) $('stor-folder-path').focus();
    });
    $('stor-folder-go').addEventListener('click', () => startScan('folder', $('stor-folder-path').value));
    $('stor-folder-path').addEventListener('keydown', (ev) => { if (ev.key === 'Enter') startScan('folder', $('stor-folder-path').value); });
    $('stor-cancel').addEventListener('click', cancel);
    PC.t.onChange(render); // 화면 언어가 바뀌면 진행 줄·안내를 지금 언어로 다시 쓴다(본체 호출 0)
    render();
  }

  global.PC.storScan = {
    start: start, readStatus: readStatus, track: track, busy: busy, setStatus: setStatus,
    onChange: (fn) => { listeners.push(fn); },
    lastScanId: () => lastScanId, windirstat: () => windirstat,
  };
})(window);
