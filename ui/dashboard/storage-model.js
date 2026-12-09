'use strict';
/* 저장공간 탭의 순수 계산 — 화면 모양 없이 본체 응답을 정리하고 규칙을 적용한다(미리 체크 규칙 · 합계 · 추세 문구).
   응답 필드는 MASTERPLAN-R3 D-10 표 기준이며, 표가 정하지 않은 모양(분류 합계 · 점검 건수 등)은 여러 이름을 받아 준다. */
(function (global) {
  const PC = global.PC;
  const F = PC.format;
  const T = PC.storText;

  /** 저장공간 탭의 크기 글자 한 곳(R13 T-F 4) — 단위는 크기에 맞게(format.js fmtSize: B·KB·MB·GB, 진짜 0 은 "0 B"). GB 고정이 아니다. */
  const size = (bytes) => F.fmtSize(bytes);
  const num = (v, d) => (typeof v === 'number' && isFinite(v) ? v : d);
  const arr = (v) => (Array.isArray(v) ? v : []);
  /** 오류 응답 → 보일 글자: 본체가 지금 언어로 푼 message → 코드의 문구 키(PC.t.errorMessage — message_ko 는 읽지 않는다, 영어 화면에 한국어가 섞이지 않게). */
  const errText = (e) => PC.t.errorMessage(e);
  const first = (o, keys) => {
    for (let i = 0; i < keys.length; i += 1) {
      if (o && o[keys[i]] !== undefined && o[keys[i]] !== null) return o[keys[i]];
    }
    return undefined;
  };

  // ---------- 항목 ----------

  /** 본체가 항목에 붙여 주는 규칙 이름(`rule_key` — R12-T7). 화면이 문구·파일 이름으로 규칙을 짐작하지 않는다. */
  const RULE_RECYCLE = 'recycle_bin_empty';
  const RULE_THUMBCACHE = 'thumbcache';

  /** 경고 문구의 코드(본체 응답 `warn_codes`·`vault_warn_codes` — 문구 표 키의 마지막 조각, R13 T-B4a). 화면은 문장 모양을 읽지 않고 이 코드로 알아본다. */
  const WARN = { sameDrive: 'same_drive', removable: 'removable', cloudChanging: 'cloud_changing', git: 'git_unknown' };

  /** 응답 객체의 코드 목록 칸(없으면 []). */
  function codeList(obj, name) {
    return obj && Array.isArray(obj[name]) ? obj[name].filter((c) => typeof c === 'string') : [];
  }

  /** 본체가 준 휴지통 항목 수(`item_count` — 휴지통 규칙의 행만 숫자, 그 밖은 null). 숫자가 아니면 null(화면은 '?'). */
  function recycleCount(itemCount) {
    return typeof itemCount === 'number' && isFinite(itemCount) && itemCount >= 0 ? itemCount : null;
  }

  function normItem(r) {
    const action = r.proposed_action || 'info_only';
    const explanation = PC.t.pick(r, 'explanation');
    const category = r.category || 'unknown';
    const linkInside = r.link_inside === true;
    const experimental = r.experimental === true || r.trust_level === 'experimental';
    const full = r.display_path || r.path || '';
    // [R12-T6] 되돌릴 수 없는 삭제(규칙 kind = irreversible_delete → 제안 처분 delete_irreversible — 휴지통·충돌 덤프)는 분류가 '시스템이 관리' 여도
    // 고를 수 있다(위험 경고 창 + 위험 확인 토큰을 거친다). 그 밖의 시스템 항목은 그대로 표시만.
    const irreversible = action === 'delete_irreversible';
    const ruleKey = typeof r.rule_key === 'string' ? r.rule_key : null;
    const recycle = irreversible && ruleKey === RULE_RECYCLE;
    return {
      id: r.id,
      category: category,
      // path = 전체 경로(툴팁 · 접근성 이름 · WinDirStat 인자), short = 화면 표시용 짧은 경로(R3-D9 — 본체 short_path)
      path: full,
      short: typeof r.short_path === 'string' && r.short_path !== '' ? r.short_path : full,
      size: num(r.size_bytes, 0),
      modified: typeof r.last_modified_at_ms === 'number' ? r.last_modified_at_ms : null,
      action: action,
      recommended: r.recommended === true,
      // 실험적 클라우드 항목은 본체가 storage.execute 에서 건너뛴다(확인을 받지 않음) — 화면도 선택하지 못하게 한다.
      // 적용은 아래 클라우드 카드의 2단계 확인(cloud.apply confirm_experimental)으로만 한다.
      selectable: r.selectable !== false && action !== 'info_only' && (category !== 'system_info' || irreversible) && !linkInside && !(experimental && action === 'online_only'),
      irreversible: irreversible,
      recycle: recycle,
      ruleKey: ruleKey,
      recycleItems: recycle ? recycleCount(r.item_count) : null,
      // 썸네일 캐시(thumbcache — 등급 주의, 미리 고르지 않음 D-7): 본체가 준 규칙 이름으로 안다
      thumb: action === 'delete_regenerable' && ruleKey === RULE_THUMBCACHE,
      explanation: explanation,
      // 시스템 폴더 저장값 행의 "N시간 전에 잰 값"(본체 숫자 칸 — 0 = 1시간 안, 새로 잰 값은 null)
      storedAge: typeof r.stored_age_hours === 'number' && isFinite(r.stored_age_hours) && r.stored_age_hours >= 0 ? r.stored_age_hours : null,
      linkInside: linkInside,
      isDir: r.is_directory !== false,
      experimental: experimental,
      executed: r.executed_action || null,
      result: r.result || null,
      detail: r.error_detail || null,
    };
  }

  /** 미리 체크해도 되는 항목 (F-03.5): 본체가 추천(recommended)한 직접 삭제 항목과, 실험적이 아닌 클라우드의 온라인 전용 항목뿐.
      격리 이동 항목·사용자 규칙·실험적 클라우드·표시만 항목은 본체가 추천이라고 해도 체크하지 않는다. */
  function preChecked(it) {
    // 되돌릴 수 없는 항목·썸네일 캐시(주의)는 본체가 추천이라고 해도 미리 체크하지 않는다(F-35.2·F-35.3)
    if (!it.recommended || !it.selectable || it.executed || it.irreversible || it.thumb) return false;
    return it.action === 'delete_regenerable' || (it.action === 'online_only' && !it.experimental);
  }

  /** 아직 체크 상태를 모르는 항목에만 초기값을 정한다(사용자가 바꾼 값은 다시 읽어도 그대로). */
  function initSelection(items, sel) {
    items.forEach((it) => {
      if (!sel.has(it.id)) sel.set(it.id, preChecked(it));
    });
  }

  function selectedItems(items, sel) {
    return items.filter((it) => sel.get(it.id) === true && it.selectable && !it.executed);
  }

  function sumItems(list) {
    return { count: list.length, bytes: list.reduce((s, it) => s + it.size, 0) };
  }

  /** 시스템 폴더 합계가 "마지막으로 잰 값" 이면 몇 시간 전 값인가 (R3-D8 · R3-D2). 본체는 그 행에 스캔 시각 기준 나이를 숫자 칸
      `stored_age_hours`(0 = 1시간 안)로 준다(R13 T-B4a — 예전에는 문구를 정규식으로 읽었다) — 여기서 스캔 시작 뒤 지난 시간을 더한다. 새로 잰 값이면 null. */
  function storedAgeHours(items, scanStartedMs, nowMs) {
    let best = null;
    arr(items).forEach((it) => {
      if (!it || it.category !== 'system_info') return;
      const h = typeof it.storedAge === 'number' ? it.storedAge : null;
      if (h !== null && (best === null || h > best)) best = h;
    });
    if (best === null) return null;
    const since = typeof scanStartedMs === 'number' && typeof nowMs === 'number' ? Math.max(0, nowMs - scanStartedMs) : 0;
    return best + Math.floor(since / 3600000);
  }

  /** storedAgeHours 의 화면 문구. */
  function storedAgeText(hours) {
    if (hours === null || hours === undefined) return '';
    return hours < 1 ? PC.t('dash.storage.sys_age_within') : PC.t('dash.storage.sys_age_hours', { n: hours });
  }

  // ---------- 분류 합계 · 추세 ----------

  /** storage.items 의 분류 합계 7종 -> 표 순서의 [{category, count, bytes}]. 배열 · 객체 · 숫자만 있는 객체를 모두 받는다. */
  function normTotals(resp) {
    const raw = first(resp, ['category_totals', 'totals', 'categories']);
    const by = {};
    if (Array.isArray(raw)) {
      raw.forEach((t) => { if (t && t.category) by[t.category] = t; });
    } else if (raw && typeof raw === 'object') {
      Object.keys(raw).forEach((k) => { by[k] = raw[k]; });
    }
    return T.CATEGORIES.map((c) => {
      const t = by[c.key];
      if (typeof t === 'number') return { category: c.key, count: 0, bytes: t };
      return { category: c.key, count: num(first(t, ['item_count', 'count']), 0), bytes: num(first(t, ['size_bytes', 'bytes', 'total_bytes']), 0) };
    });
  }

  /** F-03.19: "지난 7일 -38.0GB". 못 구하면 null. */
  function trendText(trend) {
    if (!trend || typeof trend !== 'object') return null;
    const d = first(trend, ['delta_bytes', 'change_bytes', 'delta']);
    if (typeof d !== 'number') return null;
    const days = num(trend.days, 7);
    if (d === 0) return PC.t('dash.storage.trend_same', { days: days });
    return PC.t('dash.storage.trend_delta', { days: days, sign: d < 0 ? '-' : '+', size: F.fmtSize(Math.abs(d)) });
  }

  // ---------- 미리보기 ----------

  function normPreview(raw) {
    const items = arr(raw.items).map((i) => ({
      id: first(i, ['item_id', 'id']),
      disposition: i.disposition || 'quarantine',
      reversible: i.reversible === true,
      sameVolume: i.same_volume === true ? true : (i.same_volume === false ? false : null),
      size: num(i.size_bytes, 0),
      warn: PC.t.pickList(i, 'warn'),
      warnCodes: codeList(i, 'warn_codes'),
    }));
    const t = raw.totals || {};
    const irrev = num(t.irreversible_count, items.filter((i) => i.disposition === 'delete_regenerable').length);
    return {
      token: raw.token,
      needsRoot: raw.needs_quarantine_root === true,
      vaultWarn: PC.t.pickList(raw, 'vault_warn'),
      vaultWarnCodes: codeList(raw, 'vault_warn_codes'),
      items: items,
      totals: { count: num(t.count, items.length), bytes: num(t.bytes, 0), irreversible: irrev, freedNow: num(t.freed_now_bytes, 0) },
    };
  }

  /** 경고 코드(응답 `warn_codes`·`vault_warn_codes` — 문구 키의 마지막 조각) → 지금 언어 문구. 응답의 `warn` 글자는 받은 시점의 언어로 굳으므로(언어를 바꿔도
      다시 받지 않는 화면) 코드로 표에서 다시 찾는다(R13 T-F 5). prefix = 키 앞머리(`storage.warn.` 미리보기·보관함 · `cloud.warn.` 클라우드). 표에 없으면 null. */
  function warnByCode(code, prefix) {
    const key = (prefix || 'storage.warn.') + code;
    return typeof code === 'string' && PC.t.has(key) ? PC.t(key) : null;
  }

  /** 경고 줄 목록(texts = 응답 글자, codes = 같은 자리의 코드): 코드로 지금 언어 문구를 찾고, 코드가 없거나 표에 없으면 응답이 준 글자 그대로. */
  function warnLines(texts, codes, prefix) {
    return arr(texts).map((w, i) => warnByCode(arr(codes)[i], prefix) || w);
  }

  /** 미리보기의 경고 문구 중 그 코드(WARN.*)의 것 — 표에서 지금 언어로, 없으면 응답이 준 글자, 그래도 없으면 03 원문 대체 문구. 코드와 문구는 같은 자리(같은 순서의 두 목록)다. */
  function pickWarn(preview, code, fallback) {
    const vi = preview.vaultWarnCodes.indexOf(code);
    if (vi >= 0 && typeof preview.vaultWarn[vi] === 'string') return warnByCode(code) || preview.vaultWarn[vi];
    for (let i = 0; i < preview.items.length; i += 1) {
      const j = preview.items[i].warnCodes.indexOf(code);
      if (j >= 0 && typeof preview.items[i].warn[j] === 'string') return warnByCode(code) || preview.items[i].warn[j];
    }
    return fallback;
  }

  // ---------- 결과 ----------

  function resultCounts(items) {
    const out = { total: 0, ok: 0, other: 0, byResult: {}, freedBytes: 0, deleted: 0, quarantined: 0, onlineOnly: 0, quarantinedSame: 0 };
    items.filter((it) => it.executed).forEach((it) => {
      out.total += 1;
      out.byResult[it.result || 'pending'] = (out.byResult[it.result || 'pending'] || 0) + 1;
      if (it.result === 'ok') {
        out.ok += 1;
        if (it.executed === 'deleted') { out.deleted += 1; out.freedBytes += it.size; }
        if (it.executed === 'quarantined') out.quarantined += 1;
        if (it.executed === 'online_only') out.onlineOnly += 1;
      } else {
        out.other += 1;
      }
    });
    return out;
  }

  // ---------- 격리 원장 ----------

  function normLedger(r) {
    const state = r.state || 'failed';
    const note = r.note || null;
    const attached = r.volume_attached !== false;
    const partialCopy = state === 'failed' && T.PARTIAL_COPY_NOTES.indexOf(note) >= 0;
    const live = state === 'verified' || state === 'source_removed';
    return {
      // 본체(payload.rs `list`)는 원장 번호를 `ledger_id` 로 준다 — 2026-11-16 실사용 확인에서 `id` 만 읽어 복원·비우기가
      // "ledger_id 는 1 이상 정수여야 합니다" 로 실패(R3-D10). `id` 는 옛 가짜 응답 호환으로만 남긴다.
      id: typeof r.ledger_id === 'number' ? r.ledger_id : r.id,
      path: r.original_path || '',
      short: r.short_original_path || r.original_path || '',
      restorePath: r.restore_path || null,
      restoreShort: r.short_restore_path || r.restore_path || null,
      size: num(r.size_bytes, 0),
      movedAt: typeof r.moved_at_ms === 'number' ? r.moved_at_ms : null,
      state: state,
      note: note,
      attached: attached,
      candidate: r.purge_candidate === true,
      restorable: typeof r.restorable === 'boolean' ? r.restorable : live,
      purgeable: attached && (typeof r.purgeable === 'boolean' ? r.purgeable : (state === 'source_removed' || partialCopy)),
      partialCopy: partialCopy,
      removePartial: state === 'verified' && note === 'source_remove_partial',
      // 분리된 드라이브의 항목은 불일치로 세지 않는다(F-03.20) — 볼 수 없는 파일을 어긋났다고 말하지 않는다
      mismatch: attached && (!!r.mismatch || (state !== 'restored' && state !== 'purged' && T.MISMATCH_NOTES.indexOf(note) >= 0)),
      done: state === 'restored' || state === 'purged',
    };
  }

  /** 짧은 경로를 [앞부분, 끝 이름] 으로 나눈다(R3-D9 — 화면은 앞부분을 말줄임으로 줄이고 끝 이름은 늘 보인다).
      앞부분은 마지막 구분자까지(구분자 포함), 구분자가 없으면 앞부분은 빈 글자. */
  function splitPath(p) {
    const s = typeof p === 'string' ? p : '';
    const t = s.replace(/[\\/]+$/, '');
    const cut = Math.max(t.lastIndexOf('\\'), t.lastIndexOf('/'));
    return cut < 0 ? { head: '', tail: s } : { head: s.slice(0, cut + 1), tail: s.slice(cut + 1) };
  }

  /** 선택할 항목이 하나도 없을 때의 안내(R3-D9). 아직 실행하지 않은 스캔에서만 쓴다 — 실행 결과를 보고 있으면 null.
      cleaned = 이 화면에서 방금 정리를 실행했다(완료 1개 이상). scope = 스캔 종류(큰 폴더 찾기면 그 단추 안내를 빼다). */
  function emptyHint(items, cleaned, scope) {
    const list = arr(items);
    if (list.some((it) => it.executed)) return null;
    if (list.some((it) => it.selectable)) return null;
    return T.NONE_SELECTABLE + (cleaned ? T.AFTER_CLEAN_TAIL : '') + (scope === 'profile_large' ? '' : T.FIND_LARGE_TAIL);
  }

  /** 격리 보관함 위치(quarantine.roots 의 current) -> 경로 글자. 본체는 {value, state, usable, problem_ko} 를 준다(payload.rs roots). */
  function rootValue(cur) {
    if (typeof cur === 'string') return cur;
    if (!cur || typeof cur !== 'object') return '';
    return cur.value || cur.path || cur.mount || '';
  }

  /** 점검 결과(quarantine.check) -> 한 줄. 건수 이름은 missing_file · missing_ledger · hash_mismatch. */
  function checkText(resp) {
    const src = (resp && (resp.counts || resp)) || {};
    const parts = [];
    let total = 0;
    Object.keys(T.CHECK_LABEL).forEach((k) => {
      const n = num(src[k], 0);
      total += n;
      if (n > 0) parts.push(PC.t('dash.quarantine.check_part', { label: T.CHECK_LABEL[k], n: n }));
    });
    return total === 0 ? PC.t('dash.quarantine.check_ok') : PC.t('dash.quarantine.check_bad', { n: total, parts: parts.join(' · ') });
  }

  global.PC.storModel = {
    size: size, num: num, arr: arr, errText: errText, first: first, normItem: normItem, preChecked: preChecked, initSelection: initSelection,
    selectedItems: selectedItems, sumItems: sumItems, normTotals: normTotals, trendText: trendText, normPreview: normPreview,
    pickWarn: pickWarn, warnByCode: warnByCode, warnLines: warnLines, resultCounts: resultCounts, normLedger: normLedger, checkText: checkText,
    storedAgeHours: storedAgeHours, storedAgeText: storedAgeText, splitPath: splitPath, emptyHint: emptyHint, rootValue: rootValue,
    recycleCount: recycleCount, WARN: WARN, codeList: codeList,
  };
})(window);
