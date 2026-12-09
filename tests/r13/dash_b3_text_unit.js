'use strict';
/* 대시보드 2부 문구(R13 T-B3) — 저장공간·격리 보관함·클라우드·내 기기·Claude 연결 카드의 글자 표와 화면 파일의 짝 시험. 앱을 띄우지 않는다(node 만, 외부 패키지 없음).

   보는 것:
     ① 크기 표기 한 곳(format.js fmtSize) — 같은 열에 "1009.2 MB" 와 "1.0 GB" 가 섞이지 않는다 / 월-일 시:분(shortDateTime)
     ② 새 표 묶음 5개(dash_storage_view·dash_quarantine·dash_cloud·dash_peers·dash_hooks)의 모든 키가 화면 코드 어딘가에서 쓰인다(죽은 줄 0)
     ③ 화면 코드가 부르는 전체 키(`'dash.….'` 글자 그대로)가 모두 표에 있다 — 두 언어가 비어 있지 않고 자리 표시자가 같다
     ④ 옛 글자 상수 모듈(storage-text·peers-text·claude-text)의 모든 항목이 한국어·영어 두 언어에서 키 꼴이 아니고, 영어에 한글이 없다
     ⑤ "덱/deck" 용어는 사용자 문구에 없다("패널/panel" 로 통일 — CTO 결정 2026-12-07) / 테마 이름 "어둡게·밝게"

     node tests/r13/dash_b3_text_unit.js <저장소 경로>
   종료 코드: 0 = 모두 통과. */
const fs = require('fs');
const path = require('path');
const vm = require('vm');
const { coreTables, tableReply } = require('./dash_i18n_shim.js');

const repo = process.argv[2] || path.resolve(__dirname, '..', '..');
const ui = path.join(repo, 'ui', 'dashboard');
let passed = 0;
let failed = 0;

function check(name, ok, detail) {
  if (ok) {
    passed += 1;
    console.log('PASS ' + name);
  } else {
    failed += 1;
    console.log('FAIL ' + name + (detail !== undefined ? ' :: ' + String(typeof detail === 'string' ? detail : JSON.stringify(detail)).slice(0, 600) : ''));
  }
}

const HANGUL = /[ㄱ-ㆎ가-힣]/;
const KEY_LIKE = /\b(?:dash|native|winset|tools|memory|error|i18n|item|notify)\.[a-z0-9_]+(?:\.[a-z0-9_]+)*\b/;
const read = (f) => fs.readFileSync(path.join(ui, f), 'utf8');
/** 주석을 지운 코드(문자열 안의 // 는 건드리지 않는 단순판 — 줄 첫머리 // 와 블록 주석만). */
const codeOf = (src) => src.replace(/\/\*[\s\S]*?\*\//g, '').split('\n').filter((l) => !/^\s*\/\//.test(l)).join('\n');
const TABLE = coreTables(repo);
const GROUP_FILES = ['dash_storage_view.rs', 'dash_quarantine.rs', 'dash_cloud.rs', 'dash_peers.rs', 'dash_hooks.rs'];
const dir = path.join(repo, 'crates', 'pcdeck-core', 'src', 'i18n', 'table');
const keysOf = (f) => {
  const src = fs.readFileSync(path.join(dir, f), 'utf8');
  const re = /\bt\(\s*"([a-z0-9_.]+)"/g;
  const out = [];
  let m;
  while ((m = re.exec(src)) !== null) out.push(m[1]);
  return out;
};

// ① 크기 · 시각 표기 ----------------------------------------------------------------------------------
function loadFormat() {
  const sb = { window: null };
  sb.window = sb;
  vm.createContext(sb);
  sb.PC = { t: (k) => k };
  new vm.Script(read('format.js')).runInContext(sb);
  return sb.PC.format;
}
{
  const F = loadFormat();
  const MIB = 1048576;
  const GIB = 1073741824;
  const KIB = 1024;
  check('크기: 1 MB 이상 1000 MB 미만은 MB 소수 한 자리', F.fmtSize(420 * MIB) === '420.0 MB' && F.fmtSize(999.9 * MIB) === '999.9 MB' && F.fmtSize(MIB) === '1.0 MB', [F.fmtSize(999.9 * MIB)]);
  check('크기: 1000 MB 이상은 GB(1009.2 MB 와 1.0 GB 가 같은 열에 섞이지 않는다)', !/ MB$/.test(F.fmtSize(1000 * MIB)) && !/ MB$/.test(F.fmtSize(1009.2 * MIB)) && F.fmtSize(GIB) === '1.0 GB' && F.fmtSize(1009.2 * MIB).endsWith(' GB'), [F.fmtSize(1000 * MIB), F.fmtSize(1009.2 * MIB)]);
  // R13 T-F 4(CTO 결정): 1000~1023 MiB 는 반올림 "1.0 GB"(예전 "0.9 GB" 가 아니다)
  check('크기: 한 열의 경계 값이 모두 한 단위로 정렬된다(999 MB → 1000 MB → 1 GiB → 100 GiB)', [999 * MIB, 1000 * MIB, 1023 * MIB, GIB, 100 * GIB].map(F.fmtSize).join('|') === '999.0 MB|1.0 GB|1.0 GB|1.0 GB|100 GB', [999 * MIB, 1000 * MIB, 1023 * MIB, GIB, 100 * GIB].map(F.fmtSize).join('|'));
  // R13 T-F 4: GB 고정이 아니다 — 작은 값은 B·KB·MB 로 보이고 진짜 0 은 "0 B" 라서 "0.0 GB" 와 구분된다
  check('크기: 진짜 0 은 "0 B", 1000 B 미만은 바이트 정수', F.fmtSize(0) === '0 B' && F.fmtSize(1) === '1 B' && F.fmtSize(512) === '512 B' && F.fmtSize(999) === '999 B', [F.fmtSize(0), F.fmtSize(512)]);
  check('크기: 1000 B ~ 1 MB 는 KB 소수 한 자리(1000~1023 B 는 "1.0 KB")', F.fmtSize(1000) === '1.0 KB' && F.fmtSize(1536) === '1.5 KB' && F.fmtSize(300 * KIB) === '300.0 KB' && F.fmtSize(999.9 * KIB) === '999.9 KB', [F.fmtSize(1536), F.fmtSize(999.9 * KIB)]);
  check('크기: 단위 경계에서 "1000.0 KB" 가 나오지 않고 다음 단위로 올라간다', F.fmtSize(1000 * KIB) === '1.0 MB' && F.fmtSize(1023 * KIB) === '1.0 MB' && F.fmtSize(1000 * MIB - 1) === '1.0 GB' && !/^1000\.0/.test(F.fmtSize(1024000 - 10)), [F.fmtSize(1000 * KIB), F.fmtSize(1000 * MIB - 1)]);
  check('크기: 음수·비정상은 0 B', F.fmtSize(-5) === '0 B' && F.fmtSize(NaN) === '0 B' && F.fmtSize(undefined) === '0 B' && F.fmtSize(Infinity) === '0 B');
  const t0 = new Date(2026, 11, 5, 3, 26).getTime();
  const now = new Date(2026, 11, 8, 12, 0).getTime();
  // R13 T-F 7(CTO 결정): 표·목록 줄 = 올해 "월-일 시:분", 연도가 다르면 "연-월-일 시:분" / 보관·기록 날짜(dateTime) = 늘 "연-월-일 시:분"
  check('시각: shortDateTime = 올해 "월-일 시:분"(두 언어 공통), dateTime = 연도 포함', F.shortDateTime(t0, now) === '12-05 03:26' && F.dateTime(t0) === '2026-12-05 03:26', [F.shortDateTime(t0, now)]);
  const t1 = new Date(2025, 11, 30, 23, 59).getTime();
  check('시각: shortDateTime 은 연도가 다르면 연도를 붙인다(작년·내년)', F.shortDateTime(t1, now) === '2025-12-30 23:59' && F.shortDateTime(new Date(2027, 0, 2, 4, 5).getTime(), now) === '2027-01-02 04:05', [F.shortDateTime(t1, now)]);
  check('시각: 지금(nowMs 없음) 기준 — 올해 값은 연도 없이', F.shortDateTime(Date.now()).length === 11 && F.dateTime(Date.now()).length === 16, [F.shortDateTime(Date.now())]);
  const code = ['tools-common.js', 'agent-sessions.js'].map((f) => codeOf(read(f))).join('\n');
  check('크기 표기는 한 곳 — 도구 탭·세션 표가 fmtSize 를 부른다(자기 임계값 없음)', /F\.fmtSize\(/.test(code) && !/F\.GIB \? F\.fmtGb/.test(code) && !/\+ ' MB'/.test(code));
}

// ② 죽은 줄 · ③ 전체 키 ---------------------------------------------------------------------------------
const files = fs.readdirSync(ui).filter((f) => f.endsWith('.js'));
const allCode = files.map((f) => codeOf(read(f))).join('\n') + '\n' + codeOf(read('index.html').replace(/<!--[\s\S]*?-->/g, ''));
const tokens = new Set();
{
  const re = /'([^'\\\n]*)'/g;
  let m;
  while ((m = re.exec(allCode)) !== null) tokens.add(m[1]);
}
{
  const dead = [];
  GROUP_FILES.forEach((f) => {
    keysOf(f).forEach((key) => {
      const parts = key.split('.');
      const rest = parts.slice(2).join('.');
      const used = tokens.has(key) || tokens.has(rest) || parts.slice(2).some((seg) => tokens.has(seg) && allCode.indexOf(parts.slice(0, 2).join('.') + '.') >= 0
        && (allCode.indexOf("'" + parts.slice(0, 3).join('.') + ".'") >= 0 || allCode.indexOf("'" + parts.slice(0, 2).join('.') + ".'") >= 0 || allCode.indexOf("'" + parts.slice(0, 2).join('.') + "_'") >= 0
          || allCode.indexOf("'" + parts.slice(0, 3).join('.') + "_'") >= 0 || allCode.indexOf("'" + parts.slice(0, 2).join('.') + '.\'') >= 0));
      if (!used) dead.push(key);
    });
  });
  check('새 묶음 5개의 모든 키가 화면 코드에서 쓰인다(죽은 줄 0)', dead.length === 0, dead);
}
{
  const used = new Set();
  const re = /'(dash\.[a-z0-9_.]*[a-z0-9_])'/g;
  let m;
  while ((m = re.exec(allCode)) !== null) used.add(m[1]);
  const absent = Array.from(used).filter((k) => !(k in TABLE.ko));
  check('화면 코드가 글자 그대로 부르는 dash.* 키 ' + used.size + '개가 모두 표에 있다', absent.length === 0, absent);
  const ph = (s) => (s.match(/\{[a-z0-9_]+\}/g) || []).sort().join();
  const bad = Array.from(used).filter((k) => k in TABLE.ko && (!TABLE.ko[k].trim() || !TABLE.en[k].trim() || ph(TABLE.ko[k]) !== ph(TABLE.en[k])));
  check('그 키들은 두 언어 모두 비어 있지 않고 자리 표시자가 같다', bad.length === 0, bad);
}
{
  const bad = [];
  GROUP_FILES.forEach((f) => keysOf(f).forEach((k) => { if (HANGUL.test(TABLE.en[k]) || !HANGUL.test(TABLE.ko[k]) && !/^dash\.hooks\.title$|^dash\.peers\.perm\.none$/.test(k) && /[가-힣]/.test(TABLE.en[k])) bad.push(k); }));
  check('새 묶음 5개: 영어 열에 한글이 없다', bad.length === 0, bad);
  const quotes = [];
  GROUP_FILES.forEach((f) => keysOf(f).forEach((k) => { if (/"/.test(TABLE.ko[k]) || /"/.test(TABLE.en[k])) quotes.push(k); }));
  check('새 묶음 5개: 문구에 큰따옴표 0(작은따옴표 사용)', quotes.length === 0, quotes);
  const deck = [];
  GROUP_FILES.concat(fs.readdirSync(dir).filter((f) => /^(dash_|native_)/.test(f))).forEach((f) => keysOf(f).forEach((k) => {
    if (/(^|[^가-힣])덱|\bdecks?\b/i.test(TABLE.ko[k]) || /\bdecks?\b/i.test(TABLE.en[k])) deck.push(k);
  }));
  check('"덱/deck" 용어가 사용자 문구에 없다(패널/panel 로 통일 — 키 이름은 그대로)', deck.length === 0, deck);
}

// ④ 옛 글자 상수 모듈 — 두 언어 모두 키 꼴·누락·(영어의)한글 0 ------------------------------------------------
async function modulesInBothLanguages() {
  for (const lang of ['ko', 'en']) {
    const sb = { window: null, console };
    sb.window = sb;
    vm.createContext(sb);
    sb.document = { getElementById: () => null };
    sb.PC = { bridge: { connected: true, on: () => {}, call: (cmd) => Promise.resolve(tableReply(repo, lang)) } };
    ['format.js', 'dom.js', 'winset-text.js', 'storage-text.js', 'peers-text.js', 'claude-text.js', 'update-text.js'].forEach((f) => new vm.Script(read(f), { filename: f }).runInContext(sb));
    await sb.PC.t.ready();
    const texts = [];
    const walk = (v, where, depth) => {
      if (depth > 4) return;
      if (typeof v === 'string') { texts.push([where, v]); return; }
      if (typeof v === 'function') {
        // 자리 표시자 함수: 인자 몇 개든 글자를 돌려주는 것만 본다
        try { const r = v('A', 'B', 'C'); if (typeof r === 'string') texts.push([where + '()', r]); } catch (e) { /* 순수 함수가 아니면 건너뜀 */ }
        return;
      }
      if (v && typeof v === 'object') Object.keys(v).forEach((k) => walk(v[k], where + '.' + k, depth + 1));
    };
    walk(sb.PC.storText, 'storText', 0);
    walk(sb.PC.peersText.T, 'peersText.T', 0);
    walk(sb.PC.claudeText.T, 'claudeText.T', 0);
    walk(sb.PC.updateText, 'updateText', 0);
    const keyLike = texts.filter((t) => KEY_LIKE.test(t[1]));
    check('[' + lang + '] 글자 상수 모듈 ' + texts.length + '개 항목 — 키 꼴 글자 0', keyLike.length === 0 && texts.length > 150, keyLike.slice(0, 4));
    const empty = texts.filter((t) => t[1].trim() === '');
    check('[' + lang + '] 글자 상수 모듈 — 빈 글자 0', empty.length === 0, empty.slice(0, 4));
    if (lang === 'en') {
      const hangul = texts.filter((t) => HANGUL.test(t[1]));
      check('[en] 글자 상수 모듈 — 한글 0', hangul.length === 0, hangul.slice(0, 4));
    }
    check('[' + lang + '] 찾지 못한 키 0(PC.t.missing)', sb.PC.t.missing().length === 0, sb.PC.t.missing().slice(0, 6));
    // 함수·꼬리 글자도 한 번씩
    const X = sb.PC.claudeText;
    const outs = [X.headline({ state: 'partial', events_installed: ['a'], events_missing: ['b'] }).text, X.ago(1e9, 1e9 - 5000), X.ago(1e9, 1e9 - 3 * 86400000), X.resultText({ action: 'remove', result: 'byte_identical' }).text,
      sb.PC.peersText.minSec(125000), sb.PC.peersText.minSec(9000), sb.PC.peersText.permLabel('relay'), sb.PC.peersText.T.WAKE_SENT('relay', 5), sb.PC.peersText.T.WAKE_SENT('direct', 5)];
    check('[' + lang + '] 합성 함수 글자(복수·시간·권한 이름·깨우기 줄) — 키 꼴 0' + (lang === 'en' ? ' · 한글 0' : ''), outs.every((s) => !KEY_LIKE.test(s) && (lang === 'ko' || !HANGUL.test(s))), outs);
  }
}

// ⑤ 용어 — 테마 이름 ------------------------------------------------------------------------------------
{
  check('테마 이름: 어둡게·밝게 / Dark·Light, 자동은 "자동 (어둡게)" 꼴', TABLE.ko['dash.theme.dark'] === '어둡게' && TABLE.ko['dash.theme.light'] === '밝게' && TABLE.en['dash.theme.dark'] === 'Dark' && TABLE.en['dash.theme.light'] === 'Light'
    && /^자동 \(\{theme\}\)$|^자동/.test(TABLE.ko['dash.theme.auto_with'] || '') , [TABLE.ko['dash.theme.dark'], TABLE.ko['dash.theme.light'], TABLE.ko['dash.theme.auto_with']]);
}

// ⑥ 용어 일관(R13 T-F 1·8·9) — 되돌려짐은 "원래대로 돌아간"/"changed back" 한 가지, 사용자 문구에 내부 용어(회차·R13·Task·T-…·"later update")·옛 용어("work-link"·"work connection")가 없다 ----
{
  const keys = Object.keys(TABLE.ko);
  const both = (k) => TABLE.ko[k] + '\n' + TABLE.en[k];
  const driftKeys = keys.filter((k) => /drift|settings_reverted|reapply|reverted_by_windows|not_drift_row/.test(k));
  const oldDrift = driftKeys.filter((k) => /되돌려진|put back|puts back|went back|how they were|Reverted by Windows/.test(both(k)));
  check('되돌려짐 문구(' + driftKeys.length + '줄)는 옛 말("되돌려진"·"put back"·"went back"·"Reverted by Windows")을 쓰지 않는다', driftKeys.length >= 12 && oldDrift.length === 0, oldDrift);
  check('되돌려짐 말풍선·줄·카드 제목이 한 말로: ko "원래대로 돌아…" · en "changed back"',
    TABLE.ko['native.notify.rule.settings_reverted.title'] === '설정이 원래대로 돌아감' && TABLE.en['native.notify.rule.settings_reverted.title'] === 'Settings changed back'
    && TABLE.en['native.notify.rule.settings_reverted.message'] === '{n} of your settings changed back' && TABLE.en['winset.ui.drift_title'] === '{n} of your settings changed back'
    && /원래대로 돌아간/.test(TABLE.ko['winset.ui.drift_title'] + TABLE.ko['dash.settings.drift_label']) && /change back/.test(TABLE.en['dash.settings.drift_label']));
  check('[다시 적용] 은 확인 창으로 이어지므로 줄임표: "다시 적용…"·"Re-apply…"(말풍선·되돌려짐 줄·모두)',
    TABLE.ko['native.notify.reapply'] === '다시 적용…' && TABLE.en['native.notify.reapply'] === 'Re-apply…' && TABLE.ko['winset.ui.btn_reapply'] === '다시 적용…' && TABLE.en['winset.ui.btn_reapply'] === 'Re-apply…'
    && TABLE.ko['winset.ui.btn_reapply_all'] === '모두 다시 적용…' && TABLE.en['winset.ui.btn_reapply_all'] === 'Re-apply all…');
  const dev = keys.filter((k) => /회차|\bR1[0-9]\b|\bTask\b|\bT-[A-Z0-9]|later update|다음 판|work-link|work connection|work-connection/.test(both(k)));
  // 허용: 작업 관리자의 "Task Manager"·"Task Scheduler"(Windows 프로그램 이름) · 쓰는 중인 "{what} task" 같은 일반 영어 낱말은 위 낱말 경계 검사에 걸리지 않는다
  const devReal = dev.filter((k) => !/Task Manager|Task Scheduler/.test(TABLE.en[k]) || /회차|\bR1[0-9]\b|\bT-[A-Z0-9]|later update|다음 판|work-link|work connection/.test(both(k)));
  check('사용자 문구에 내부 용어(회차·R1x·T-…·"later update")·옛 용어("work-link"·"work connection") 0 — 표 ' + keys.length + '줄 두 언어', devReal.length === 0, devReal.map((k) => [k, TABLE.ko[k].slice(0, 40), TABLE.en[k].slice(0, 60)]));
  check('옛 용어 "작업 연결 보호"(목록 없이)는 "작업 연결 보호 목록" 으로, 영어는 "Always-protected apps"', !keys.some((k) => /작업 연결 보호(?! 목록)/.test(TABLE.ko[k])) && TABLE.en['tools.startup.lock.protected_node'] === 'Node — cannot be changed (Always-protected apps)'
    && TABLE.en['dash.protect.title'] === 'Always-protected apps', keys.filter((k) => /작업 연결 보호(?! 목록)/.test(TABLE.ko[k])));
  check('목록 편집 안내: "아직 지원하지 않습니다"/"is not supported yet"', /아직 지원하지 않습니다/.test(TABLE.ko['dash.settings.presentation_apps']) && /not supported yet/.test(TABLE.en['dash.settings.presentation_apps']));
  check('머리글: 시작 프로그램 "위치"(자리 아님) · 저장공간 미리보기 "동작"(처분 아님)', TABLE.ko['tools.ui.col.location'] === '위치' && TABLE.ko['dash.storage.prev_col_action'] === '동작' && !keys.some((k) => /^(?:dash\.storage\.prev_col_|tools\.ui\.col\.)/.test(k) && /^(?:처분|자리)$/.test(TABLE.ko[k])));
}

(async () => {
  try {
    await modulesInBothLanguages();
  } catch (e) {
    failed += 1;
    console.log('FAIL 시험 중 예외 :: ' + (e && e.stack ? e.stack : e));
  }
  console.log('NODE-RESULT pass=' + passed + ' fail=' + failed);
  process.exit(failed === 0 ? 0 : 1);
})();
