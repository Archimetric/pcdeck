'use strict';
/* 본체 응답 글자의 언어(R13 T-B4a, SPEC-R13 D-2) — 영어 화면에서 본체가 실은 언어 중립 칸(`explanation`·`warn`·`message` …)이 그대로 보이고,
   옛 `*_ko`(한 판 동안 함께 오는 한국어)는 쓰이지 않는지 본다. 앱을 띄우지 않는다(node 만, 외부 패키지 없음).

   보는 것:
     ① PC.t.pick: 언어 중립 칸이 있으면 그것, 없을 때만 옛 `_ko` (목록 칸 pickList 도 같음)
     ② 저장공간 항목(normItem): 영어 설명 · 저장값 나이는 숫자 칸(stored_age_hours) · 실험적은 본체 칸(experimental) — 문장 모양으로 짐작하지 않는다
     ③ 미리보기(normPreview·pickWarn): 경고는 코드(warn_codes·vault_warn_codes)로 골라 영어 문구를 낸다
     ④ 화면 코드에 한국어 문장 모양 정규식이 남지 않았다(storage-model) · 모드 이유는 코드 칸(reason)이 아니라 reason_text 를 읽는다
     ⑤ 영구 삭제 확인 문구: 본체 표(quarantine.purge_confirm)와 화면 표(dash.quarantine.purge_phrase)가 두 언어 모두 같은 글자

     node tests/r13/dash_b4a_body_unit.js <저장소 경로>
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
const read = (f) => fs.readFileSync(path.join(ui, f), 'utf8');
/** 주석을 지운 코드(줄 첫머리 // 와 블록 주석만 — 단순판). */
const codeOf = (src) => src.replace(/\/\*[\s\S]*?\*\//g, '').split('\n').filter((l) => !/^\s*\/\//.test(l)).join('\n');

/** 영어 화면의 작은 세계: 문구 표(i18n.table = 진짜 표의 영어 열) + 저장공간 순수 계산 모듈. DOM 은 쓰지 않는다. */
async function englishWorld() {
  const sandbox = { console: console, setTimeout: (fn) => { fn(); return 1; }, clearTimeout: () => {} };
  sandbox.window = sandbox;
  vm.createContext(sandbox);
  const run = (f) => new vm.Script(read(f), { filename: f }).runInContext(sandbox);
  run('format.js');
  sandbox.PC.bridge = {
    connected: true,
    on: () => {},
    call: (cmd) => (cmd === 'i18n.table' ? Promise.resolve(tableReply(repo, 'en')) : Promise.reject({ code: 'INTERNAL', message: 'no ' + cmd })),
  };
  run('winset-text.js');
  await sandbox.PC.t.ready();
  ['storage-text.js', 'storage-model.js'].forEach(run);
  return sandbox.PC;
}

(async function main() {
  const PC = await englishWorld();
  const M = PC.storModel;

  // ① pick / pickList ------------------------------------------------------------------------------
  check('pick: 언어 중립 칸이 먼저(영어) — 옛 _ko 는 대체일 뿐', PC.t.pick({ message: 'Could not read', message_ko: '읽지 못했습니다' }, 'message') === 'Could not read');
  check('pick: 언어 중립 칸이 없을 때만 옛 _ko(이전 판 본체 호환)', PC.t.pick({ message_ko: '읽지 못했습니다' }, 'message') === '읽지 못했습니다');
  check('pickList: 목록 칸도 언어 중립 이름 먼저', JSON.stringify(PC.t.pickList({ warn: ['A'], warn_ko: ['가'] }, 'warn')) === '["A"]');

  // ② 항목 -------------------------------------------------------------------------------------------
  const EN = coreTables(repo).en;
  const KO = coreTables(repo).ko;
  const item = M.normItem({
    id: 7, category: 'system_info', proposed_action: 'info_only', size_bytes: 1,
    explanation: EN['storage.rule.windows_system_dirs.explanation'] + ' ' + EN['storage.explain.stored_ago'].replace('{age_hours}', '30'),
    explanation_ko: KO['storage.rule.windows_system_dirs.explanation'] + ' ' + KO['storage.explain.stored_ago'].replace('{age_hours}', '30'),
    stored_age_hours: 30,
  });
  check('항목 설명: 영어 화면은 본체의 영어 설명(explanation)을 쓴다 — 한글 0', item.explanation.indexOf('Windows manages these itself') === 0 && !HANGUL.test(item.explanation), item.explanation);
  check('저장값 나이: 숫자 칸(stored_age_hours)에서 — 영어 문장이어도 나이가 나온다', M.storedAgeHours([item], 0, 2 * 3600000) === 32, M.storedAgeHours([item], 0, 2 * 3600000));
  check('저장값 나이 대조군: 숫자 칸이 없으면 문장에 "30 hours ago" 가 있어도 null', M.storedAgeHours([M.normItem({ id: 8, category: 'system_info', explanation: 'measured 30 hours ago' })], 0, 0) === null);
  const exp = M.normItem({ id: 9, category: 'cloud_local_copy', proposed_action: 'online_only', recommended: true, explanation: EN['storage.explain.cloud_experimental'], experimental: true });
  check('실험적 클라우드: 본체 experimental 칸 → 고를 수 없음', exp.experimental === true && exp.selectable === false);

  // ③ 미리보기 경고 -------------------------------------------------------------------------------------
  const pv = M.normPreview({
    items: [
      { item_id: 1, disposition: 'quarantine', reversible: true, same_volume: true, size_bytes: 1,
        warn: [EN['storage.warn.same_drive'], EN['storage.warn.git_unknown']], warn_ko: [KO['storage.warn.same_drive'], KO['storage.warn.git_unknown']],
        warn_codes: ['same_drive', 'git_unknown'] },
    ],
    totals: { count: 1, bytes: 1, irreversible_count: 0, freed_now_bytes: 0 },
    needs_quarantine_root: false,
    vault_warn: [EN['storage.warn.removable']], vault_warn_ko: [KO['storage.warn.removable']], vault_warn_codes: ['removable'], token: 't',
  });
  check('미리보기 경고: 영어 문구 + 코드가 같은 자리로 온다', pv.items[0].warn[0] === EN['storage.warn.same_drive'] && pv.items[0].warnCodes[1] === 'git_unknown');
  check('pickWarn: 코드로 고른다(같은 드라이브 → 영어 문구)', M.pickWarn(pv, M.WARN.sameDrive, 'FALLBACK') === EN['storage.warn.same_drive'], M.pickWarn(pv, M.WARN.sameDrive, 'FALLBACK'));
  check('pickWarn: 보관함 경고(이동식)도 코드로', M.pickWarn(pv, M.WARN.removable, 'FALLBACK') === EN['storage.warn.removable']);
  check('pickWarn 대조군: 그 코드가 없으면 대체 문구(문장 모양으로 짐작하지 않음)', M.pickWarn(pv, M.WARN.cloudChanging, 'FALLBACK') === 'FALLBACK');

  // ④ 정적 — 한국어 문장 정규식·코드 칸 오독 ----------------------------------------------------------------
  const model = codeOf(read('storage-model.js'));
  check('storage-model.js 코드에 한글 0(문장 모양 정규식 제거)', !HANGUL.test(model), (model.match(/.*[ㄱ-ㆎ가-힣].*/) || [''])[0]);
  check('storage-preview·storage-root 가 경고를 정규식(.test)으로 읽지 않는다', !/M\.WARN\.\w+\.test\(/.test(codeOf(read('storage-preview.js')) + codeOf(read('storage-root.js'))));
  const runs = codeOf(read('modes-runs.js')) + codeOf(read('optimize-list.js'));
  check('모드·일괄 최적화 이유: 코드 칸 reason 을 pick 하지 않고 reason_text 를 읽는다', !/pick\([^,]+,\s*'reason'\)/.test(runs) && /reason_text/.test(runs));

  // ⑤ 영구 삭제 확인 문구 ------------------------------------------------------------------------------
  check('확인 문구: 본체 표 = 화면 표(한국어)', KO['quarantine.purge_confirm'] === KO['dash.quarantine.purge_phrase'] && KO['quarantine.purge_confirm'] === '영구 삭제');
  check('확인 문구: 본체 표 = 화면 표(영어)', EN['quarantine.purge_confirm'] === EN['dash.quarantine.purge_phrase'] && EN['quarantine.purge_confirm'] === 'Permanent deletion');
  const purge = codeOf(read('quarantine-purge.js'));
  check('비우기 대화: 본체 confirm_text 를 기대 문구로 쓰고, 입력한 글자를 보낸다', /pick\(pre, 'confirm_text'\)/.test(purge) && /confirm_text: norm\(input\.value\)/.test(purge));

  console.log('NODE-RESULT pass=' + passed + ' fail=' + failed);
  process.exit(failed === 0 ? 0 : 1);
})().catch((e) => {
  console.log('FAIL 예외: ' + (e && e.stack ? e.stack : e));
  process.exit(1);
});
