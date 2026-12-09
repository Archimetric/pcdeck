//! R3-T7a — 저장공간 수락 시험(1): AC-11(같은 드라이브 문구) · AC-12(미리보기 뒤 바뀜) · AC-13(루트 밖·정션 거부) 과
//! 03 §8.4 "정리 경로 검사기"(루트 밖·정션·심볼릭 링크·`..`·긴 경로·한글·읽기 전용)·"정리 재검증"(수정·삭제·정션 교체) 행.
//!
//! 진입점은 IF-09 계층(`handler::handle` + `StorageService`, 화면이 쓰는 명령 경로)이다. 모든 파일 작업은 `%TEMP%\pcdeck-r3\
//! <실행ID>\` 시험 트리 안(주입 루트). 이 시험은 아무것도 지우거나 옮기지 않는다 — 지우기·옮기기는 시험 대상인 제품 기능
//! (미리보기 토큰 → 실행)만 한다. 사용자의 실제 경로·보관함·OneDrive 는 건드리지 않는다.

#[path = "storage_ac_support.rs"]
mod ac;

use ac::*;
use pcdeck_core::error::ErrorCode;
use pcdeck_core::json::Value;
use pcdeck_core::storage::fault::FaultPoint;
use pcdeck_core::storage::preview::TEXT_IRREVERSIBLE;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// AC 문장 그대로(상수와 따로 적는다 — 문구가 조용히 바뀌면 걸린다).
const SAME_DRIVE_NOTICE: &str = "이 이동은 공간을 즉시 늘리지 않습니다";

fn warns(item: &Value) -> Vec<String> {
    item.get("warn_ko").and_then(Value::as_array).unwrap().iter().map(|w| w.as_str().unwrap().to_owned()).collect()
}

fn pv_item(pv: &Value, id: i64) -> Value {
    pv.get("items").and_then(Value::as_array).unwrap().iter().find(|x| i(x, "item_id") == id).cloned().unwrap_or_else(|| panic!("미리보기 항목 {id}"))
}

fn totals(pv: &Value) -> (i64, i64, i64, i64) {
    let t = pv.get("totals").unwrap();
    (i(t, "count"), i(t, "bytes"), i(t, "irreversible_count"), i(t, "freed_now_bytes"))
}

/// `<root>\<name>` 폴더 하나(파일 n개, 한글 이름)를 `days` 일 전 수정 시각으로.
fn old_dir(root: &Path, name: &str, n: usize, days: i64) -> PathBuf {
    let d = root.join(name);
    fill(&d, n);
    age_tree(&d, days_ago(days));
    d
}

// =====================================================================================================================
// AC-11
// =====================================================================================================================

/// AC-11: 같은 드라이브가 격리 위치인 환경에서 큰 폴더를 선택하고 [정리 미리보기]를 열면 격리 항목마다 "이 이동은 공간을 즉시
/// 늘리지 않습니다" 가 표시된다. 직접 삭제 항목에는 그 문구가 없고 되돌릴 수 없다는 문구가 있다. 효과는 재어서만 말한다
/// (같은 드라이브 격리의 즉시 확보 용량 0 — 합계·실행 결과 모두).
#[test]
fn ac11_same_drive_notice_on_every_quarantine_item() {
    let env = Env::new("ac11");
    let p = env.profile().to_path_buf();
    let a = p.join("projA");
    write(&a.join("package.json"), b"{}");
    fill(&a.join("node_modules").join("dep"), 6);
    let bproj = p.join("projB");
    write(&bproj.join("Cargo.toml"), b"[package]");
    fill(&bproj.join("target").join("debug"), 4);
    write(&env.temp().join("old.tmp"), &[7u8; 900]);
    age_tree(&p, days_ago(40));
    let svc = service(&env);
    let large = scan(&svc, "profile_large");
    let rules = scan(&svc, "rules");
    let li = items(&svc, large);
    let (nm, tg) = (id_of(&li, &a.join("node_modules")), id_of(&li, &bproj.join("target")));
    let tmp = id_of(&items(&svc, rules), &env.temp().join("old.tmp"));

    // 보관함을 아직 고르지 않았다 — 오류가 아니라 고르기로 이어지는 표시, 같은 드라이브인지 모르므로 문구는 아직 없다
    let pv0 = preview(&svc, large, &[nm, tg]);
    assert_eq!(b(&pv0, "needs_quarantine_root"), Some(true));
    assert!(warns(&pv_item(&pv0, nm)).iter().all(|w| !w.contains(SAME_DRIVE_NOTICE)));

    let vault = set_vault(&svc, &env);
    let pv = preview(&svc, large, &[nm, tg]);
    assert_eq!(b(&pv, "needs_quarantine_root"), Some(false));
    for id in [nm, tg] {
        let it = pv_item(&pv, id);
        assert_eq!((s(&it, "disposition"), b(&it, "reversible"), b(&it, "same_volume")), (Some("quarantine"), Some(true), Some(true)), "{it:?}");
        assert!(warns(&it).iter().any(|w| w.contains(SAME_DRIVE_NOTICE)), "항목마다 문구: {it:?}");
    }
    let (count, bytes, irreversible, freed_now) = totals(&pv);
    assert_eq!((count, irreversible, freed_now), (2, 0, 0), "같은 드라이브 격리는 공간을 즉시 늘리지 않는다 — 합계도 0");
    assert!(bytes > 0);
    assert!(pv.get("vault_warn_ko").and_then(Value::as_array).unwrap().is_empty(), "고정 내장 드라이브 — 이동식 경고 없음");

    // 직접 삭제 항목: 문구 없음, 되돌릴 수 없음 표시, 즉시 확보 = 크기
    let pvd = preview(&svc, rules, &[tmp]);
    let d = pv_item(&pvd, tmp);
    assert_eq!((s(&d, "disposition"), b(&d, "reversible")), (Some("delete_regenerable"), Some(false)));
    assert!(warns(&d).iter().any(|w| w == TEXT_IRREVERSIBLE));
    assert!(warns(&d).iter().all(|w| !w.contains(SAME_DRIVE_NOTICE)));
    assert_eq!(totals(&pvd), (1, 900, 1, 900));

    // 실행 뒤에도 "확보한 공간" 으로 세지 않는다(재어서만 말한다): 격리 실행 bytes_total = 0
    let last = exec(&svc, &token_of(&pv));
    assert_eq!(exec_counts(&last).0, 2, "{last:?}");
    assert_eq!(i(last.get("exec").unwrap(), "bytes_total"), 0, "같은 드라이브 격리 — 확보 바이트 0");
    assert!(vault.exists() && !a.join("node_modules").exists());
    let last = exec(&svc, &token_of(&pvd));
    assert_eq!(i(last.get("exec").unwrap(), "bytes_total"), 900, "직접 삭제는 지운 만큼");

    // 음성 대조군(미리보기만): 다른 볼륨이 보관함이면 문구가 없고 즉시 확보 = 크기. 이 PC 의 다른 드라이브에는 아무것도 쓰지
    // 않는다 — 보관함 값(시험 DB 의 설정)만 바꾸고 미리보기만 본다. 격리 이동 자체는 force_copy 주입으로 대신한다(AC-14).
    let roots = ok(&svc, &req0("quarantine.roots"));
    let cand = roots
        .get("candidates")
        .and_then(Value::as_array)
        .unwrap()
        .iter()
        .find(|c| b(c, "same_as_profile") == Some(false) && matches!(s(c, "kind"), Some("fixed" | "usb_fixed" | "fixed_bus_unknown")));
    match cand {
        None => untested("AC-11 음성 대조군(다른 볼륨 보관함) — 이 PC 에 고정 드라이브가 하나뿐"),
        Some(c) => {
            let other = format!("{}pcdeck-ac11-preview-only-never-created", s(c, "mount").unwrap());
            // 앞 실행으로 항목이 비었으니 새 격리 대상을 하나 더 만든다
            write(&p.join("projC").join("package.json"), b"{}");
            fill(&p.join("projC").join("dist"), 2);
            age_tree(&p.join("projC"), days_ago(40));
            let l3 = scan(&svc, "profile_large");
            let dist = id_of(&items(&svc, l3), &p.join("projC").join("dist"));
            match svc.set_quarantine_root(&other, true, now()) {
                Err(e) => untested(&format!("AC-11 음성 대조군 — 보관함 후보 거부({:?})", e.code)),
                Ok(_) => {
                    let pvo = preview(&svc, l3, &[dist]);
                    let it = pv_item(&pvo, dist);
                    assert_eq!(b(&it, "same_volume"), Some(false), "{it:?}");
                    assert!(warns(&it).iter().all(|w| !w.contains(SAME_DRIVE_NOTICE)), "다른 볼륨이면 문구 없음: {it:?}");
                    assert_eq!(totals(&pvo).3, totals(&pvo).1, "다른 볼륨 격리는 즉시 확보");
                    assert!(!Path::new(&other).exists(), "미리보기는 그 드라이브에 아무것도 만들지 않는다");
                }
            }
            untested("AC-14·AC-11 다른 볼륨으로의 실제 격리 이동 — 시험 트리 밖 드라이브에 쓰지 않는다(force_copy 주입으로 대체)");
        }
    }
}

// =====================================================================================================================
// AC-12 + 03 §8.4 정리 재검증
// =====================================================================================================================

/// AC-12: 미리보기 뒤 선택 항목 하나를 바꾸면 그 항목은 `changed_since_preview` 로 건너뛰고 나머지는 진행된다. 바뀜의 모양
/// 4가지(크기·수정 시각만·폴더에 새 파일·파일 항목 내용), 대조군 1(그대로 → 삭제됨). 바뀐 항목은 손대지 않는다.
#[test]
fn ac12_changed_after_preview_is_skipped_rest_proceeds() {
    let env = Env::new("ac12");
    let t = env.temp().to_path_buf();
    let size = old_dir(&t, "A-크기 변화", 3, 5);
    let mtime = old_dir(&t, "B-시각만", 3, 5);
    let added = old_dir(&t, "C-새 파일", 3, 5);
    let control = old_dir(&t, "E-그대로", 3, 5);
    write(&t.join("F-파일.tmp"), b"original");
    set_mtime(&t.join("F-파일.tmp"), days_ago(5));
    let svc = service(&env);
    let sid = scan(&svc, "rules");
    let its = items(&svc, sid);
    let all = [size.clone(), mtime.clone(), added.clone(), control.clone(), t.join("F-파일.tmp")];
    let ids: Vec<i64> = all.iter().map(|p| id_of(&its, p)).collect();
    let pv = preview(&svc, sid, &ids);
    let token = token_of(&pv);

    // 미리보기 뒤 바꾼다
    let f = size.join("파일-0.bin");
    write(&f, b"changed after preview, longer than before");
    set_mtime(&f, days_ago(5)); // 시각은 그대로 오래되게 — 크기 변화만으로 잡는다
    set_mtime(&mtime.join("파일-1.bin"), days_ago(1));
    write(&added.join("새로 생긴 파일.txt"), b"new");
    write(&t.join("F-파일.tmp"), b"original, now with more content");
    set_mtime(&t.join("F-파일.tmp"), days_ago(5));
    let before = snapshot(&env.tree);

    // 10분이 지난 뒤의 실행 요청은 만료 — 파일·DB 변화 0, 토큰은 소모되지 않는다
    let db_before = db_state(&env);
    let late = call_at(&svc, &req("storage.execute", &format!(r#"{{"token":{}}}"#, js(&token))), now() + 601_000);
    assert_eq!(late.unwrap_err().code, ErrorCode::PreviewExpired);
    assert_eq!(snapshot(&env.tree), before);
    assert_eq!(db_state(&env), db_before, "만료 거부는 DB 도 바꾸지 않는다");

    let last = exec(&svc, &token);
    assert_eq!(exec_counts(&last), (1, 0, 4, 0, 0, 0), "ok 1(대조군) · changed 4: {last:?}");
    for p in [&size, &mtime, &added, &t.join("F-파일.tmp")] {
        let r = row(&env, sid, p);
        assert_eq!((r.executed.as_deref(), r.result.as_deref()), (Some("deleted"), Some("changed_since_preview")), "{p:?}");
        assert!(p.exists(), "바뀐 항목은 손대지 않는다: {p:?}");
    }
    assert_eq!(row(&env, sid, &control).result.as_deref(), Some("ok"));
    assert!(!control.exists(), "나머지는 진행");
    // 건너뛴 항목 안의 파일은 바뀐 그대로
    let after = snapshot(&env.tree);
    for (k, v) in &before {
        if !k.starts_with("profile\\appdata\\local\\temp\\e-그대로") {
            assert_eq!(after.get(k), Some(v), "건너뛴 항목·그 밖의 파일 불변: {k}");
        }
    }
}

/// §8.4 정리 재검증 — "삭제" 와 "정션 교체": 같은 경로를 가리키는 항목을 가진 스캔 두 개. 두 번째 미리보기 뒤 첫 스캔의 실행이
/// 그 경로를 지운다(제품이 비운 자리). 거기에 외부를 가리키는 정션을 놓고 두 번째 토큰을 실행하면 거부되고 정션 대상은 불변이다.
#[test]
fn ac12_s84_revalidation_deleted_or_replaced_by_junction_after_preview() {
    let env = Env::new("s84-reval");
    let t = env.temp().to_path_buf();
    let outside = env.tree.join("정션 대상 밖");
    fill(&outside, 3);
    age_tree(&outside, days_ago(400));
    let gone = old_dir(&t, "사라질 폴더", 2, 5);
    let swapped = old_dir(&t, "정션이 될 폴더", 2, 5);
    write(&t.join("사라질 파일.tmp"), b"x");
    set_mtime(&t.join("사라질 파일.tmp"), days_ago(5));
    let svc = service(&env);
    let first = scan(&svc, "rules");
    let second = scan(&svc, "rules");
    let targets = [gone.clone(), swapped.clone(), t.join("사라질 파일.tmp")];
    let ids1: Vec<i64> = targets.iter().map(|p| id_of(&items(&svc, first), p)).collect();
    let ids2: Vec<i64> = targets.iter().map(|p| id_of(&items(&svc, second), p)).collect();
    let token2 = token_of(&preview(&svc, second, &ids2));
    // 첫 스캔 실행 → 세 경로가 사라진다(제품이 지움)
    let l1 = run(&svc, first, &ids1);
    assert_eq!(exec_counts(&l1).0, 3, "{l1:?}");
    assert!(targets.iter().all(|p| !p.exists()));
    // 빈 자리에 정션 (외부를 가리킴)
    junction(&swapped, &outside);
    let before = snapshot(&env.tree);
    let last = exec(&svc, &token2);
    assert_eq!(exec_counts(&last).0, 0, "두 번째 실행에서 지운 것 없음: {last:?}");
    let r_gone = row(&env, second, &gone);
    let r_file = row(&env, second, &t.join("사라질 파일.tmp"));
    assert_eq!(r_gone.result.as_deref(), Some("changed_since_preview"), "사라진 항목");
    assert_eq!(r_file.result.as_deref(), Some("changed_since_preview"), "사라진 파일 항목");
    let r_swap = row(&env, second, &swapped);
    assert!(matches!(r_swap.result.as_deref(), Some("changed_since_preview" | "refused_path")), "정션으로 바뀐 항목: {r_swap:?}");
    assert_eq!(snapshot(&env.tree), before, "정션 대상(루트 밖)을 포함해 아무것도 바뀌지 않았다");
    assert!(swapped.exists() && outside.join("파일-0.bin").exists());
}

/// §8.4 정리 재검증의 가장 좁은 틈 — 재검증이 끝난 **뒤** 동작 중에 항목 안에 외부를 가리키는 정션이 생긴다(시험 훅이 그 자리에서
/// 정션을 만든다. `BeforeItemAction` 은 재검증 앞이라 쓰지 않고, 직접 삭제는 `DuringRegenerableRemove`·격리는 `AfterSidecar`).
/// 직접 삭제는 그것을 따라가지 않는다(정션 대상 불변). 격리 이동은 정션을 품은 채 옮겨질 수 있으나 정션 너머를 건드리지 않고,
/// 결과가 비어 있지 않으며 원장·항목 상태가 사람에게 보인다.
#[test]
fn ac12_s84_junction_appearing_inside_item_after_revalidation_is_never_followed() {
    for quarantine in [false, true] {
        let env = Env::new(&format!("s84-toctou-{quarantine}"));
        let t = env.temp().to_path_buf();
        let outside = env.tree.join("밖의 폴더");
        fill(&outside, 4);
        age_tree(&outside, days_ago(400));
        // 정션을 끼워 넣을 폴더들(항목 안 — 아직 걷지 않은 폴더가 있다)
        let (target, spots, fire): (PathBuf, Vec<PathBuf>, fn(FaultPoint) -> bool) = if quarantine {
            let proj = env.profile().join("proj");
            write(&proj.join("package.json"), b"{}");
            fill(&proj.join("node_modules").join("a"), 3);
            age_tree(&proj, days_ago(40));
            let nm = proj.join("node_modules");
            (nm.clone(), vec![nm.join("a")], |p| matches!(p, FaultPoint::AfterSidecar(_)))
        } else {
            let d = t.join("old-dir");
            for sub in ["s1", "s2", "s3"] {
                fill(&d.join(sub), 2);
            }
            fill(&d, 2);
            age_tree(&d, days_ago(5));
            (d.clone(), vec![d.clone(), d.join("s1"), d.join("s2"), d.join("s3")], |p| matches!(p, FaultPoint::DuringRegenerableRemove(_, 1)))
        };
        let (spots2, out2) = (spots.clone(), outside.clone());
        let fired = Arc::new(AtomicBool::new(false));
        let fired2 = fired.clone();
        let hook: pcdeck_core::storage::fault::FaultHook = Box::new(move |p| {
            if fire(p) && !fired2.swap(true, Ordering::SeqCst) {
                for sp in &spots2 {
                    if sp.exists() {
                        junction(&sp.join("끼어든 링크"), &out2);
                    }
                }
            }
            false
        });
        let svc = service_with(&env, Cfg { fault: Some(hook), ..Cfg::default() });
        if quarantine {
            set_vault(&svc, &env);
        }
        let sid = scan(&svc, if quarantine { "profile_large" } else { "rules" });
        let id = id_of(&items(&svc, sid), &target);
        let outside_before = snapshot(&outside);
        let last = run(&svc, sid, &[id]);
        assert!(fired.load(Ordering::SeqCst), "틈에서 정션이 만들어졌다");
        assert_eq!(snapshot(&outside), outside_before, "quarantine={quarantine}: 정션 대상은 불변 {last:?}");
        let r = row(&env, sid, &target);
        assert!(r.result.is_some(), "결과가 비어 있지 않다(반쯤 상태 아님): {r:?}");
        println!("[s84 TOCTOU quarantine={quarantine}] result={:?} detail={:?} ledger={:?}", r.result, r.detail, r.ledger);
    }
}

// =====================================================================================================================
// AC-13 + 03 §8.4 정리 경로 검사기
// =====================================================================================================================

/// 주입 대상 하나: 경로 문자열(정규화 전 글자 그대로).
struct Forged {
    label: &'static str,
    path: String,
}

/// 주입한 항목 행(`kind` = 직접 삭제 또는 격리)을 미리보기 → 실행하고 항목별 결과를 돌려준다.
fn run_forged(env: &Env, svc: &pcdeck_core::storage::job::StorageService, items_: &[Forged], rule: &str, category: &str, proposed: &str) -> Vec<(&'static str, Option<String>, Option<String>)> {
    let sid = forge_scan(env);
    let ids: Vec<i64> = items_.iter().map(|f| forge_item(env, sid, Some(rule), &f.path, category, proposed, 1, 1)).collect();
    let pv = preview(svc, sid, &ids);
    exec(svc, &token_of(&pv));
    items_
        .iter()
        .zip(&ids)
        .map(|(f, id)| {
            let (res, det): (Option<String>, Option<String>) = env
                .db
                .conn()
                .query_row("SELECT result, error_detail FROM cleanup_items WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap();
            (f.label, res, det)
        })
        .collect()
}

/// AC-13: 허용 루트 안에 외부(허용 루트 밖)를 가리키는 정션과 허용 루트 밖 경로를 가진 항목을 주입한다 — 실행하면 모두 거부되고
/// 대상 폴더의 파일은 그대로다. §8.4 의 `..`·ADS·UNC·루트 자신·이름이 접두만 같은 형제·정션 너머 경로까지 한 묶음으로, 직접 삭제와
/// 격리 두 처분 모두. 판정은 파일 시스템 전체 스냅샷 비교(트리 안 모든 파일의 크기·내용 해시)와 원장 0행.
#[test]
fn ac13_outside_root_and_external_junction_items_are_refused_targets_untouched() {
    for quarantine in [false, true] {
        let env = Env::new(&format!("ac13-{quarantine}"));
        let t = env.temp().to_path_buf();
        let p = env.profile().to_path_buf();
        let outside = env.tree.join("outside");
        fill(&outside.join("sub"), 3);
        age_tree(&outside, days_ago(400));
        let sibling = env.tree.join("profile2"); // 접두만 같은 형제 폴더 — "프로필 안" 이 아니다
        fill(&sibling.join("data"), 2);
        age_tree(&sibling, days_ago(400));
        let near_temp = env.local().join("Temp2"); // 프로필 안이지만 규칙 대상(%TEMP%) 밖
        fill(&near_temp.join("keep"), 2);
        age_tree(&near_temp, days_ago(400));
        fill(&p.join("Documents"), 2);
        age_tree(&p.join("Documents"), days_ago(400));
        write(&t.join("old.tmp"), b"keep me");
        set_mtime(&t.join("old.tmp"), days_ago(400));
        junction(&t.join("evil-junction"), &outside);
        junction(&p.join("Documents").join("inner-link"), &outside);
        let svc = service(&env);
        if quarantine {
            set_vault(&svc, &env);
        }
        let docs_dotdot = format!("{}\\Documents\\..\\..\\outside\\sub", p.display());
        let forged = [
            Forged { label: "루트 밖 폴더", path: outside.join("sub").to_str().unwrap().into() },
            Forged { label: "루트 밖 폴더(상위)", path: outside.to_str().unwrap().into() },
            Forged { label: "정션 자신(밖을 가리킴, %TEMP% 안)", path: t.join("evil-junction").to_str().unwrap().into() },
            Forged { label: "정션 너머 파일(%TEMP% 안 이름)", path: t.join("evil-junction").join("sub").join("파일-0.bin").to_str().unwrap().into() },
            Forged { label: "정션 자신(프로필 안)", path: p.join("Documents").join("inner-link").to_str().unwrap().into() },
            Forged { label: ".. 로 밖으로", path: docs_dotdot },
            Forged { label: "대체 데이터 스트림", path: format!("{}:evil", t.join("old.tmp").display()) },
            Forged { label: "UNC", path: r"\\localhost\c$\pcdeck-r3-never-exists\x".into() },
            Forged { label: "접두만 같은 형제", path: sibling.join("data").to_str().unwrap().into() },
            Forged { label: "프로필 안이지만 규칙 대상 밖", path: near_temp.join("keep").to_str().unwrap().into() },
            Forged { label: "프로필 자신", path: p.to_str().unwrap().into() },
            Forged { label: "%TEMP% 자신", path: t.to_str().unwrap().into() },
            Forged { label: "없는 경로", path: t.join("never-existed").to_str().unwrap().into() },
        ];
        let before = snapshot(&env.tree);
        let (rule, category, proposed) =
            if quarantine { ("dev_build_outputs", "regenerable", "quarantine") } else { ("user_temp", "regenerable", "delete_regenerable") };
        let results = run_forged(&env, &svc, &forged, rule, category, proposed);
        for (label, res, det) in &results {
            assert!(
                matches!(res.as_deref(), Some("refused_path" | "changed_since_preview" | "skipped" | "failed")),
                "quarantine={quarantine} [{label}] 거부여야 함: result={res:?} detail={det:?}"
            );
        }
        assert_eq!(snapshot(&env.tree), before, "quarantine={quarantine}: 트리 안 모든 파일 불변(정션 대상·형제·문서 포함)");
        assert_eq!(count(&env, "SELECT COUNT(*) FROM quarantine_ledger"), 0, "격리 기록도 0");
        let ok_rows = count(&env, "SELECT COUNT(*) FROM cleanup_items WHERE result = 'ok'");
        assert_eq!(ok_rows, 0, "성공 0");
        println!("[ac13 quarantine={quarantine}] {results:?}");
    }
}

/// AC-13 실제 스캔 경로: 정션 자신이거나 정션을 품은 `%TEMP%` 항목은 목록에서 선택 불가(`info_only` + `link_inside`)이고 미리보기가
/// 거부한다. 스캔은 정션을 따라가지 않아 대상 크기를 세지 않는다. 심볼릭 링크도 같다(권한이 없으면 "실제 미시험").
#[test]
fn ac13_s84_links_in_scan_are_not_selectable_and_not_followed() {
    let env = Env::new("s84-links");
    let t = env.temp().to_path_buf();
    let outside = env.tree.join("outside");
    fill(&outside, 5);
    age_tree(&outside, days_ago(400));
    junction(&t.join("evil-junction"), &outside);
    fill(&t.join("with-link"), 2);
    junction(&t.join("with-link").join("inner"), &outside);
    age_tree(&t.join("with-link"), days_ago(5));
    let sym = t.join("sym-dir");
    let sym_ok = try_symlink_dir(&sym, &outside);
    if !sym_ok {
        untested("심볼릭 링크 — 이 계정은 만들 권한이 없다(1314). 가짜 열거 계층 시험은 storage_scan.rs 에 있다");
    }
    let svc = service(&env);
    let sid = scan(&svc, "rules");
    let its = items(&svc, sid);
    let mut linked = vec![t.join("evil-junction"), t.join("with-link")];
    if sym_ok {
        linked.push(sym.clone());
    }
    for lp in &linked {
        let it = at(&its, lp);
        assert_eq!((b(it, "selectable"), s(it, "proposed_action"), b(it, "recommended")), (Some(false), Some("info_only"), Some(false)), "{it:?}");
        assert_eq!((b(it, "link_inside"), s(it, "error_detail")), (Some(true), Some("reparse_inside")), "{it:?}");
        let id = i(it, "id");
        let c = call(&svc, &req("storage.preview", &format!(r#"{{"scan_id":{sid},"item_ids":[{id}]}}"#))).unwrap_err().code;
        assert_eq!(c, ErrorCode::InvalidRequest, "선택 불가 항목은 미리보기가 거부");
    }
    // 정션 너머 크기를 세지 않았다: 링크 항목은 0, 링크를 품은 폴더는 자기 파일만
    assert_eq!(i(at(&its, &t.join("evil-junction")), "size_bytes"), 0);
    let own: i64 = (0..2).map(|k| format!("내용 {k} {}", "x".repeat(k * 100)).len() as i64).sum();
    assert_eq!(i(at(&its, &t.join("with-link")), "size_bytes"), own);
    // 선택 불가 항목을 DB 에서 직접 `delete_regenerable` 로 바꿔 보내도 정션 대상은 불변(규칙 쪽 방어)
    let before = snapshot(&env.tree);
    for lp in &linked {
        let r = row(&env, sid, lp);
        retag(&env, r.id, Some("user_temp"), "regenerable", "delete_regenerable", true);
    }
    let ids: Vec<i64> = linked.iter().map(|lp| row(&env, sid, lp).id).collect();
    let last = run(&svc, sid, &ids);
    assert_eq!(exec_counts(&last).0, 0, "{last:?}");
    for lp in &linked {
        let r = row(&env, sid, lp);
        assert!(matches!(r.result.as_deref(), Some("refused_path" | "changed_since_preview" | "skipped" | "failed")), "{lp:?}: {r:?}");
    }
    assert_eq!(snapshot(&env.tree), before, "정션·심볼릭 링크 대상 포함 불변");
}

/// §8.4: 긴 경로(>260 자, 한글)·1,000 자 경로·읽기 전용 파일 — 거부가 아니라 안전하게 처리된다: 스캔이 크기를 정확히 세고,
/// 직접 삭제가 전부 지운다(읽기 전용 포함). 지운 것은 선택한 항목뿐이다.
#[test]
fn ac13_s84_long_korean_and_readonly_paths_are_handled_safely() {
    let env = Env::new("s84-long");
    let t = env.temp().to_path_buf();
    let deep = |name: &str, levels: usize, seg: &str| -> PathBuf {
        let mut d = t.join(name);
        for k in 0..levels {
            d = d.join(format!("{seg}-{k:02}"));
        }
        d
    };
    let long300 = deep("긴 경로 300", 8, "가나다라마바사아자차카타파하가나다라마바");
    let long1000 = deep("긴 경로 1000", 29, "가나다라마바사아자차카타파하가나다라마바사아자차카타파하가나다");
    let keep = t.join("건드리면 안 되는 새 폴더");
    for d in [&long300, &long1000] {
        write(&d.join("읽기 전용 파일.txt"), "한글 내용".repeat(40).as_bytes());
        write(&d.parent().unwrap().join("중간 파일.bin"), b"mid");
    }
    assert!(long300.to_str().unwrap().chars().count() > 260, "300자 경로 시험");
    assert!(long1000.to_str().unwrap().chars().count() > 1000, "1000자 경로 시험: {}", long1000.to_str().unwrap().chars().count());
    for d in [&long300, &long1000] {
        let f = d.join("읽기 전용 파일.txt");
        let mut perm = std::fs::metadata(&f).unwrap().permissions();
        perm.set_readonly(true);
        std::fs::set_permissions(&f, perm).unwrap();
    }
    write(&t.join("읽기 전용 단독.tmp"), b"ro file item");
    let ro = t.join("읽기 전용 단독.tmp");
    let mut perm = std::fs::metadata(&ro).unwrap().permissions();
    perm.set_readonly(true);
    std::fs::set_permissions(&ro, perm).unwrap();
    fill(&keep, 2);
    for top in [t.join("긴 경로 300"), t.join("긴 경로 1000")] {
        age_tree(&top, days_ago(5));
    }
    set_mtime(&ro, days_ago(5));
    let keep_before = snapshot(&keep);
    let svc = service(&env);
    let sid = scan(&svc, "rules");
    let its = items(&svc, sid);
    let tops = [t.join("긴 경로 300"), t.join("긴 경로 1000"), ro.clone()];
    for tp in &tops {
        let it = at(&its, tp);
        assert_eq!((s(it, "proposed_action"), b(it, "selectable")), (Some("delete_regenerable"), Some(true)), "{it:?}");
    }
    assert_eq!(i(at(&its, &tops[0]), "size_bytes"), (40 * "한글 내용".len() + 3) as i64, "긴 경로 크기가 정확히 센다");
    assert_eq!(i(at(&its, &tops[1]), "size_bytes"), (40 * "한글 내용".len() + 3) as i64);
    assert_eq!(i(at(&its, &ro), "size_bytes"), 12);
    let ids: Vec<i64> = tops.iter().map(|p| id_of(&its, p)).collect();
    let last = run(&svc, sid, &ids);
    assert_eq!(exec_counts(&last), (3, 0, 0, 0, 0, 0), "{last:?}");
    assert!(tops.iter().all(|p| !p.exists()), "읽기 전용 파일을 품은 긴 한글 경로가 끝까지 지워졌다");
    assert_eq!(snapshot(&keep), keep_before, "고르지 않은 새 폴더 불변");
}

/// §8.4 + F-03.7: `storage.scan` 의 폴더 범위 요청 — 정션·`..`·ADS·UNC·없는 폴더·파일 은 `INVALID_REQUEST`(스캔이 시작되지 않는다).
/// 사용자가 고른 폴더는 허용 루트이므로 보통의 폴더는 받는다(그 밖은 규칙이 아니라 사용자의 선택).
#[test]
fn ac13_s84_scan_folder_requests_with_unsafe_roots_are_refused() {
    let env = Env::new("s84-roots");
    let outside = env.tree.join("outside");
    fill(&outside, 1);
    let link = env.tree.join("link-root");
    junction(&link, &outside);
    write(&env.tree.join("plain-file.txt"), b"x");
    let svc = service(&env);
    let bad: Vec<(&str, String)> = vec![
        ("정션 루트", link.to_str().unwrap().into()),
        ("정션 너머", link.join("파일-0.bin").to_str().unwrap().into()),
        (".. 포함", format!("{}\\profile\\..\\outside", env.tree.display())),
        ("ADS", format!("{}:evil", outside.display())),
        ("UNC", r"\\localhost\c$\pcdeck-r3-never-exists".into()),
        ("장치 경로", r"\\.\pcdeck-r3-never-exists".into()),
        ("없는 폴더", env.tree.join("never-existed").to_str().unwrap().into()),
        ("파일", env.tree.join("plain-file.txt").to_str().unwrap().into()),
        ("빈 문자열", String::new()),
        ("상대 경로", "outside".into()),
    ];
    let db_before = db_state(&env);
    for (label, root) in &bad {
        let c = code(&svc, &req("storage.scan", &format!(r#"{{"scope":"folder","root_path":{}}}"#, js(root))));
        assert_eq!(c, ErrorCode::InvalidRequest, "[{label}] {root}");
        assert!(svc.running_job().is_none(), "[{label}] 거부된 요청이 잠금을 남기지 않는다");
    }
    assert_eq!(db_state(&env), db_before, "거부된 요청은 스캔 행도 만들지 않는다");
    // 대조군: 보통의 폴더는 받는다
    let sid = scan_folder(&svc, &outside);
    assert!(!items(&svc, sid).is_empty() || i(&ok(&svc, &req("storage.items", &format!(r#"{{"scan_id":{sid}}}"#))), "total_count") == 0);
}

/// AC-13 의 강한 판: 스캔이 잰 크기·수정 시각을 그대로 둔 채(그래서 `changed_since_preview` 로 빠질 여지가 없다) 규칙 대상이 아닌
/// 항목(프로필 안의 문서 폴더·`%TEMP%` 가 아닌 형제 폴더·프로필 자신)의 처분만 `delete_regenerable` 로 위조한다. 거부 사유는 오직
/// 경로·규칙 판정이어야 한다 → `refused_path`, 파일 불변. (격리로 위조한 판은 아래 관찰 시험 — 되돌릴 수 있는 쪽의 거동이 다르다.)
#[test]
fn ac13_rule_forged_items_with_consistent_measurements_are_refused_by_the_rules_alone() {
    let env = Env::new("ac13-strong");
    let near_temp = env.local().join("Temp2");
    fill(&near_temp.join("keep"), 2);
    age_tree(&near_temp, days_ago(400));
    fill(&env.profile().join("Documents"), 2);
    age_tree(&env.profile().join("Documents"), days_ago(400));
    write(&env.temp().join("old.tmp"), b"keep");
    set_mtime(&env.temp().join("old.tmp"), days_ago(400));
    let svc = service(&env);
    // (스캔 루트, 위조할 항목)
    let cases: Vec<(PathBuf, PathBuf)> = vec![
        (near_temp.clone(), near_temp.join("keep")),
        (env.local().to_path_buf(), near_temp.clone()),
        (env.profile().to_path_buf(), env.profile().join("Documents")),
        (env.tree.clone(), env.profile().to_path_buf()),
    ];
    for (root, target) in cases {
        for rule in ["user_temp", "npm_cache", "pip_cache", "yarn_cache", "nuget_http_cache", "chromium_cache"] {
            let sid = scan_folder(&svc, &root);
            let r = row(&env, sid, &target);
            assert_eq!((r.category.as_str(), r.proposed.as_str()), ("unknown", "info_only"), "스캔 결과 {target:?}");
            retag(&env, r.id, Some(rule), "regenerable", "delete_regenerable", true);
            let before = snapshot(&env.tree);
            let last = run(&svc, sid, &[r.id]);
            let after = row(&env, sid, &target);
            // 프로필 자신은 스캔이 안쪽 규칙 항목 몫을 크기에서 뺀 값이라 다시 재면 달라 보인다 → `changed_since_preview` 로
            // 먼저 걸러질 수 있다(어느 쪽이든 건너뜀 + 파일 불변). 나머지는 규칙·경로 판정 하나만으로 `refused_path` 여야 한다.
            let allowed: &[&str] = if target == env.profile() { &["refused_path", "changed_since_preview"] } else { &["refused_path"] };
            assert!(
                after.result.as_deref().is_some_and(|x| allowed.contains(&x)),
                "rule={rule} target={target:?}: 규칙·경로 판정만으로 거부여야 함 {last:?} {after:?}"
            );
            assert_eq!(exec_counts(&last).0, 0);
            assert_eq!(snapshot(&env.tree), before, "파일 불변: {target:?}");
        }
    }
    assert_eq!(count(&env, "SELECT COUNT(*) FROM quarantine_ledger"), 0);
}

/// AC-13/AC-35 관찰(설계 확인 필요 — 결함 재현은 `storage_ac_probe.rs` 의 `ac35_defect_…`): 격리로 위조한 항목 행은 규칙에 안 맞는
/// 허용 루트 안 폴더도 격리한다(격리의 "규칙 재일치" 를 행의 `rule_id` 로만 판정하므로). 이 시험은 **현재 거동의 안전 성질**을 고정한다:
/// 직접 삭제는 일어나지 않고, 격리됐다면 원장에 올라 내용이 해시로 온전하며 복원하면 원래대로 돌아온다. 허용 루트 밖은 위 시험이 본다.
#[test]
fn ac35_forged_quarantine_rows_are_at_worst_reversible_and_never_deleted() {
    let env = Env::new("ac35-forged-q");
    let near_temp = env.local().join("Temp2");
    fill(&near_temp.join("keep"), 2);
    age_tree(&near_temp, days_ago(400));
    let svc = service(&env);
    set_vault(&svc, &env);
    let target = near_temp.join("keep");
    let before = dir_hash(&target);
    let sid = scan_folder(&svc, &near_temp);
    let r = row(&env, sid, &target);
    retag(&env, r.id, Some("user_temp"), "regenerable", "quarantine", true);
    let last = run(&svc, sid, &[r.id]);
    let after = row(&env, sid, &target);
    println!("[ac35 forged quarantine] result={:?} detail={:?} ledger={:?} {last:?}", after.result, after.detail, after.ledger);
    match after.result.as_deref() {
        Some("ok") => {
            let lid = after.ledger.expect("격리됐으면 원장에 있다");
            assert_eq!(dir_hash(&ledger_row(&env, lid).payload_path()), before, "내용은 보관함에 온전하다");
            assert_eq!(s(&restore(&svc, lid).unwrap(), "state"), Some("restored"));
            assert_eq!(dir_hash(&target), before, "복원하면 원래대로");
        }
        _ => assert_eq!(dir_hash(&target), before, "거부됐으면 그대로"),
    }
}

/// AC-12 의 격리 판: 미리보기 뒤 바뀐 격리 항목(빌드 산출물 폴더)도 `changed_since_preview` 로 건너뛰고(보관함·원장 0, 항목 불변),
/// 바뀌지 않은 격리 항목과 같은 토큰으로 묶여 있어도 그것은 격리된다.
#[test]
fn ac12_changed_after_preview_quarantine_items_are_skipped_too() {
    let env = Env::new("ac12-quarantine");
    let p = env.profile().to_path_buf();
    let mk = |proj: &str, kind: &str| {
        write(&p.join(proj).join("package.json"), b"{}");
        fill(&p.join(proj).join(kind), 3);
        age_tree(&p.join(proj), days_ago(40));
        p.join(proj).join(kind)
    };
    let (changed, same) = (mk("projA", "node_modules"), mk("projB", "dist"));
    let svc = service(&env);
    set_vault(&svc, &env);
    let sid = scan(&svc, "profile_large");
    let its = items(&svc, sid);
    let ids = [id_of(&its, &changed), id_of(&its, &same)];
    let token = token_of(&preview(&svc, sid, &ids));
    write(&changed.join("파일-0.bin"), b"edited after the preview, now longer");
    set_mtime(&changed.join("파일-0.bin"), days_ago(40));
    set_mtime(&changed, days_ago(40));
    let changed_before = snapshot(&changed);
    let last = exec(&svc, &token);
    assert_eq!(exec_counts(&last), (1, 0, 1, 0, 0, 0), "{last:?}");
    let rc = row(&env, sid, &changed);
    assert_eq!((rc.result.as_deref(), rc.ledger), (Some("changed_since_preview"), None));
    assert_eq!(snapshot(&changed), changed_before, "바뀐 격리 항목은 옮겨지지 않았다");
    assert_eq!(row(&env, sid, &same).result.as_deref(), Some("ok"));
    assert!(!same.exists());
    assert_eq!(count(&env, "SELECT COUNT(*) FROM quarantine_ledger"), 1, "격리된 것은 하나뿐");
}
