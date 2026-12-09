'use strict';
/* 숫자·시간 표기 (화면 쪽 한 곳). Rust 쪽 text.rs 와 같은 규칙이다:
   - "GB" = 2^30 바이트 (Windows 탐색기와 같은 숫자)
   - 100 GB 미만은 소수 한 자리(버림), 그 이상은 정수(버림)
   - 퍼센트는 (비율 x 100) 반올림 */
(function (global) {
  const GIB = 1073741824; // 2^30
  const MIB = 1048576; // 2^20
  const KIB = 1024; // 2^10

  /** 막대·패널의 text.rs fmt_gb 와 같다. */
  function fmtGb(bytes) {
    const gb = Math.max(bytes, 0) / GIB;
    if (gb < 100) return (Math.floor(gb * 10) / 10).toFixed(1);
    return String(Math.floor(gb));
  }

  /** 진단용: 소수 digits 자리 반올림 (예: 0.007). */
  function fmtGbFine(bytes, digits) {
    return (Math.max(bytes, 0) / GIB).toFixed(digits);
  }

  function fmtMib(bytes) {
    return (Math.max(bytes, 0) / MIB).toFixed(1);
  }

  /** 크기 한 줄(R13 T-B3 · T-F 4): 한 곳에서 단위를 정한다 — 같은 열에 "1009.2 MB" 와 "1.0 GB" 가 섞이지 않게.
      - 진짜 0 은 "0 B"(작은 값이 "0.0 GB" 로 보이지 않게 구분한다), 1000 B 미만은 바이트 정수.
      - 1000 B 이상 KB · 1000 KB 이상 MB(소수 한 자리 반올림) · 1000 MB 이상 GB.
      - 1000~1023 MiB 는 반올림해 "1.0 GB"(CTO 결정 — 1 GiB 미만이라 fmtGb 의 버림이면 "0.9 GB" 가 된다). 1 GiB 이상은 fmtGb(소수 한 자리 버림, 100 GB 이상 정수 — 탐색기와 같은 숫자).
      반올림이 다음 단위로 넘어가는 경계("1000.0 KB")는 다음 단위로 올린다. 숫자가 아니거나 음수면 0. */
  function fmtSize(bytes) {
    const b = typeof bytes === 'number' && isFinite(bytes) && bytes > 0 ? bytes : 0;
    if (b === 0) return '0 B';
    if (b < 1000) return Math.round(b) + ' B';
    const kb = (b / KIB).toFixed(1);
    if (b < 1000 * KIB && kb !== '1000.0') return kb + ' KB';
    const mb = (b / MIB).toFixed(1);
    if (b < 1000 * MIB && mb !== '1000.0') return mb + ' MB';
    return (b < GIB ? '1.0' : fmtGb(b)) + ' GB';
  }

  /** 비율(0~1) -> 막대와 같은 정수 퍼센트. 못 읽으면 null. */
  function percent(ratio) {
    if (typeof ratio !== 'number' || !isFinite(ratio) || ratio < 0) return null;
    return Math.round(ratio * 100);
  }

  function clockTime(ms) {
    const d = new Date(ms);
    const p = (n) => String(n).padStart(2, '0');
    return p(d.getHours()) + ':' + p(d.getMinutes()) + ':' + p(d.getSeconds());
  }

  /** 날짜 규칙 ① 보관·기록 날짜(격리 보관함 표·변경 기록·실행 기록·스캔 상세·안전 모드 시각 …) = "2026-12-08 03:41"(연도 포함). 두 언어 공통. */
  function dateTime(ms) {
    const d = new Date(ms);
    const p = (n) => String(n).padStart(2, '0');
    return d.getFullYear() + '-' + p(d.getMonth() + 1) + '-' + p(d.getDate()) + ' ' + p(d.getHours()) + ':' + p(d.getMinutes());
  }

  /** 날짜 규칙 ② 표·목록 줄 안(세션 표·되돌려짐 줄·예약 작업 표 …) = 올해면 "12-05 03:26"(월-일 시:분), 연도가 다르면 ① 의 연도 포함 꼴.
      "올해" 는 nowMs(기본 지금)의 현지 연도다. 두 언어 공통. */
  function shortDateTime(ms, nowMs) {
    const sameYear = new Date(ms).getFullYear() === new Date(typeof nowMs === 'number' ? nowMs : Date.now()).getFullYear();
    return sameYear ? dateTime(ms).slice(5) : dateTime(ms);
  }

  /** "N초 전" / "N분 전" — 글자는 문구 표(dash.format.*)에서 지금 언어로. */
  function secondsAgo(ms, nowMs) {
    const s = Math.max(0, Math.round((nowMs - ms) / 1000));
    if (s === 0) return global.PC.t('dash.format.just_now');
    if (s < 90) return global.PC.t('dash.format.sec_ago', { n: s });
    return global.PC.t('dash.format.min_ago', { n: Math.round(s / 60) });
  }

  global.PC = global.PC || {};
  global.PC.format = { GIB, MIB, fmtGb, fmtGbFine, fmtMib, fmtSize, shortDateTime, percent, clockTime, dateTime, secondsAgo };
})(window);
