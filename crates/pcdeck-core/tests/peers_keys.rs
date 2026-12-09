//! R5-T4 기기 키 파일 (PAIRING-SPEC v0.2.3 §3.1·§12.3, SECURITY-REVIEW-1b N-04, MASTERPLAN-R5 AC-72·R-24 의 코어 쪽).
//! 시험 홈은 `%TEMP%\pcdeck-core-tests\` 아래 새 폴더(RG5 — 사용자의 실제 데이터 폴더·키 파일을 열지 않는다), 끝나면 정리.
//!
//! N-04 의 [미실측] "다른 시험 홈의 키 파일도 같은 Windows 사용자 + 상수 엔트로피면 풀린다" 를 여기서 실측한다
//! (`n04_other_home_key_decrypts_and_falls_into_mismatch` — 사유가 `Decrypt` 가 아니라 `Mismatch` 임을 단정).

mod common;

use pcdeck_core::claude::receiver::sec;
use pcdeck_core::db::Database;
use pcdeck_core::home::DataHome;
use pcdeck_core::peers::keys::{self, KeyError, KeyState, Unreadable};
use pcdeck_core::peers::store;
use pcdeck_core::peers::types::{PairingRole, TrustState};
use pcdeck_core::peers::{Permission, text::normalize_str};
use std::path::Path;
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{ConvertSecurityDescriptorToStringSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::{DACL_SECURITY_INFORMATION, GetFileSecurityW, PSECURITY_DESCRIPTOR};
use windows::core::{HSTRING, PWSTR};

fn home_db(name: &str) -> (DataHome, Database) {
    let home = common::test_home(name);
    let db = Database::open(&home, "0.1.0-r5-test", 1_000).unwrap();
    (home, db)
}

fn file_bytes(home: &DataHome) -> Vec<u8> {
    std::fs::read(keys::key_path(home).unwrap()).unwrap()
}

fn put_file(home: &DataHome, bytes: &[u8]) {
    std::fs::write(keys::key_path(home).unwrap(), bytes).unwrap();
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// 파일의 DACL 을 SDDL 로(R4 `claude_token.rs` 와 같은 도우미).
fn dacl_sddl(path: &Path) -> String {
    let wide = HSTRING::from(path.as_os_str());
    let mut need = 0u32;
    let _ = unsafe { GetFileSecurityW(&wide, DACL_SECURITY_INFORMATION.0, None, 0, &mut need) };
    assert!(need > 0);
    let mut buf = vec![0u64; (need as usize).div_ceil(8)];
    let sd = PSECURITY_DESCRIPTOR(buf.as_mut_ptr().cast());
    unsafe { GetFileSecurityW(&wide, DACL_SECURITY_INFORMATION.0, Some(sd), need, &mut need) }.ok().unwrap();
    let mut text = PWSTR::null();
    unsafe { ConvertSecurityDescriptorToStringSecurityDescriptorW(sd, SDDL_REVISION_1, DACL_SECURITY_INFORMATION, &mut text, None) }
        .unwrap();
    let s = unsafe { text.to_string() }.unwrap();
    unsafe {
        let _ = LocalFree(Some(HLOCAL(text.0.cast())));
    }
    s
}

#[test]
fn not_created_until_first_use_then_ready_with_private_acl() {
    let (home, db) = home_db("keys-first");
    let st = keys::load(&home, db.conn()).unwrap();
    assert!(matches!(st, KeyState::NotCreated), "기능을 쓰기 전에는 키 파일을 만들지 않는다(P-1): {st:?}");
    assert!(!st.offers_replace(), "음성 대조군: 정상(미생성) 상태에는 [새 열쇠 만들기] 가 없다");
    assert!(!keys::key_path(&home).unwrap().exists());

    let key = keys::create_first(&home, db.conn(), "이 PC").unwrap();
    let path = keys::key_path(&home).unwrap();
    assert!(path.starts_with(home.root()) && path.ends_with("keys\\device.key"));
    let st = keys::load(&home, db.conn()).unwrap();
    let KeyState::Ready(again) = st else { panic!("Ready 기대: {st:?}") };
    assert_eq!(again.public_key(), key.public_key());
    assert!(!KeyState::Ready(again).offers_replace(), "음성 대조군: 읽을 수 있으면 버튼 없음");
    let me = store::load_self(db.conn()).unwrap().unwrap();
    assert_eq!((me.trust_state, me.public_key, me.device_id.as_str()), (TrustState::SelfDevice, *key.public_key(), key.device_id()));
    let key_ref: String = db.conn().query_row("SELECT key_ref FROM devices WHERE is_self = 1", [], |r| r.get(0)).unwrap();
    assert_eq!(key_ref, "file:keys/device.key");

    // 파일 = DPAPI 덩어리: 104바이트 블롭의 공개 값 X·magic 이 평문으로 없다. ACL = 소유자·SYSTEM 전용 보호 DACL
    let bytes = file_bytes(&home);
    assert!(bytes.len() > 104, "DPAPI 덩어리 {} 바이트", bytes.len());
    assert!(!contains(&bytes, key.public_key()), "공개 값 X 가 평문으로 들어 있으면 안 됨(블롭 통째 감쌈)");
    assert!(!contains(&bytes, b"ECKV") && !contains(&bytes, &0x564B_4345u32.to_le_bytes()), "CNG 블롭 magic 평문 없음");
    let sddl = dacl_sddl(&path);
    let sid = sec::current_user().unwrap().sid_string().unwrap();
    let (flags, aces) = sddl.split_at(sddl.find('(').unwrap());
    assert!(flags == "D:P" || flags == "D:PAI", "보호된 DACL: {sddl}");
    assert_eq!(aces, format!("(A;;FA;;;{sid})(A;;FA;;;SY)"), "{sddl}");
    println!("키 파일 {} 바이트, DACL 플래그 {flags}, ACE = 현재 사용자 FA + SYSTEM FA", bytes.len());
    assert_eq!(format!("{key:?}"), format!("DeviceKey({}, …)", key.device_id()), "Debug 에 키 값 없음");

    // 두 번째 생성은 거부 — 파일 그대로
    assert!(matches!(keys::create_first(&home, db.conn(), "이 PC"), Err(KeyError::WrongState)));
    assert_eq!(file_bytes(&home), bytes);
}

/// R-24 ① 1바이트 뒤집기 = DPAPI 무결성 실패 → 읽을 수 없음, 조용한 재생성 0(파일·자기 행 그대로).
#[test]
fn r24_flipped_byte_is_unreadable_and_never_regenerated() {
    let (home, db) = home_db("keys-flip");
    let key = keys::create_first(&home, db.conn(), "이 PC").unwrap();
    let mut bytes = file_bytes(&home);
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0x01;
    put_file(&home, &bytes);
    let st = keys::load(&home, db.conn()).unwrap();
    assert!(matches!(st, KeyState::Unreadable(Unreadable::Decrypt(_))), "{st:?}");
    assert!(st.offers_replace());
    assert_eq!(file_bytes(&home), bytes, "판정은 파일을 바꾸지 않는다(조용한 재생성 0)");
    assert_eq!(store::load_self(db.conn()).unwrap().unwrap().public_key, *key.public_key(), "자기 행 그대로");
    assert!(matches!(keys::create_first(&home, db.conn(), "x"), Err(KeyError::WrongState)), "첫 생성 경로로도 덮지 못함");
}

/// R-24 ② / N-04: 다른 시험 홈의 키 파일 — 같은 Windows 사용자·같은 엔트로피라 **풀린다**(실측) → 공개 값 ≠ 자기 행 →
/// 읽을 수 없음(`Mismatch`). DB 를 조용히 고치지 않는다.
#[test]
fn n04_other_home_key_decrypts_and_falls_into_mismatch() {
    let (home_a, db_a) = home_db("keys-n04-a");
    let (home_b, db_b) = home_db("keys-n04-b");
    let key_a = keys::create_first(&home_a, db_a.conn(), "A").unwrap();
    let key_b = keys::create_first(&home_b, db_b.conn(), "B").unwrap();
    assert_ne!(key_a.public_key(), key_b.public_key());
    put_file(&home_a, &file_bytes(&home_b));
    let st = keys::load(&home_a, db_a.conn()).unwrap();
    assert!(
        matches!(st, KeyState::Unreadable(Unreadable::Mismatch)),
        "N-04 실측: 다른 홈 파일은 DPAPI 가 풀고(Decrypt 아님) 공개 값 불일치로 떨어져야 함 — {st:?}"
    );
    println!("N-04 실측: 다른 시험 홈 키 파일 → {st:?} (DPAPI 복호 성공 → 자기 행과 불일치)");
    let me = store::load_self(db_a.conn()).unwrap().unwrap();
    assert_eq!(me.public_key, *key_a.public_key(), "DB 를 조용히 고치지 않음");
}

/// AC-72 코어 쪽: 읽을 수 없음 → [새 열쇠 만들기] → 모든 연결 기기 revoked·새 키·key_replaced → 새 키로 다시 Ready·페어링 성공.
#[test]
fn ac72_replace_key_only_from_unreadable_then_pairing_works() {
    let (home, mut db) = home_db("keys-replace");
    let (home_b, db_b) = home_db("keys-replace-b");
    let old = keys::create_first(&home, db.conn(), "이 PC").unwrap();
    keys::create_first(&home_b, db_b.conn(), "B").unwrap();
    let name = normalize_str("test-pc");
    let peer = |k: u8| store::PairedPeer {
        public_key: [k; 32],
        display_name: &name,
        app_version: None,
        transport: pcdeck_core::peers::types::Transport::Lan,
        manual_address: None,
        last_address: None,
        perm_peer_to_me: Permission::View,
        perm_me_to_peer: Permission::View,
    };
    let t = store::record_pairing_success(db.conn_mut(), PairingRole::Host, None, &peer(0x42), 10).unwrap().device_id;

    // 읽을 수 있는 상태에서는 버튼 동작도 거부
    assert!(matches!(keys::replace_unreadable(&home, db.conn_mut(), "이 PC", 20), Err(KeyError::WrongState)));
    assert_eq!(store::load_device(db.conn(), &t).unwrap().unwrap().trust_state, TrustState::Trusted);

    put_file(&home, &file_bytes(&home_b));
    assert!(keys::load(&home, db.conn()).unwrap().offers_replace());
    let (new_key, replaced) = keys::replace_unreadable(&home, db.conn_mut(), "이 PC", 30).unwrap();
    assert_ne!(new_key.public_key(), old.public_key());
    assert_eq!((replaced.revoked, replaced.old_device_id.as_deref()), (1, Some(old.device_id())));
    assert_eq!(store::load_device(db.conn(), &t).unwrap().unwrap().trust_state, TrustState::Revoked);
    let st = keys::load(&home, db.conn()).unwrap();
    let KeyState::Ready(k) = st else { panic!("새 키로 Ready 기대: {st:?}") };
    assert_eq!(k.public_key(), new_key.public_key());
    let ev: String = db
        .conn()
        .query_row("SELECT detail_json FROM event_log WHERE kind = 'peer_event' ORDER BY id DESC LIMIT 1", [], |r| r.get(0))
        .unwrap();
    assert_eq!(ev, r#"{"event":"key_replaced"}"#);
    // 새 키로 다시 페어링(같은 상대) — 저장 성공, 카운터 0
    let again = store::record_pairing_success(db.conn_mut(), PairingRole::Host, None, &peer(0x42), 40).unwrap();
    assert_eq!((again.device_id, again.trust_state), (t, TrustState::Trusted));
}

/// 9칸 표의 나머지 칸.
#[test]
fn remaining_cells_of_the_matrix() {
    // 파일 없음 + 자기 행 있음 → FileMissing
    let (home, db) = home_db("keys-missing");
    store::insert_self_row(db.conn(), &[0x5a; 32], "이 PC").unwrap();
    assert!(matches!(keys::load(&home, db.conn()).unwrap(), KeyState::Unreadable(Unreadable::FileMissing)));

    // 정상 파일 + 자기 행 없음 → OrphanFile → adopt → Ready(키 그대로)
    let (home_src, db_src) = home_db("keys-orphan-src");
    let src = keys::create_first(&home_src, db_src.conn(), "S").unwrap();
    let (home_o, db_o) = home_db("keys-orphan");
    std::fs::create_dir_all(keys::key_path(&home_o).unwrap().parent().unwrap()).unwrap();
    put_file(&home_o, &file_bytes(&home_src));
    let st = keys::load(&home_o, db_o.conn()).unwrap();
    assert!(matches!(&st, KeyState::OrphanFile(k) if k.public_key() == src.public_key()), "{st:?}");
    assert!(!st.offers_replace());
    let k = keys::adopt_orphan(&home_o, db_o.conn(), "이 PC").unwrap();
    assert_eq!(k.public_key(), src.public_key());
    assert!(matches!(keys::load(&home_o, db_o.conn()).unwrap(), KeyState::Ready(_)));

    // 손상 파일 + 자기 행 없음 → 읽을 수 없음(조용히 새로 만들지 않음) → 버튼으로 자기 행까지 새로
    let (home_c, mut db_c) = home_db("keys-corrupt-norow");
    std::fs::create_dir_all(keys::key_path(&home_c).unwrap().parent().unwrap()).unwrap();
    put_file(&home_c, b"not a dpapi blob");
    assert!(matches!(keys::load(&home_c, db_c.conn()).unwrap(), KeyState::Unreadable(Unreadable::Decrypt(_))));
    assert!(matches!(keys::create_first(&home_c, db_c.conn(), "x"), Err(KeyError::WrongState)));
    let (_, r) = keys::replace_unreadable(&home_c, db_c.conn_mut(), "이 PC", 5).unwrap();
    assert_eq!((r.old_device_id, r.revoked), (None, 0));
    assert!(matches!(keys::load(&home_c, db_c.conn()).unwrap(), KeyState::Ready(_)));

    // 상한보다 큰 파일 → TooLarge
    let (home_l, db_l) = home_db("keys-large");
    std::fs::create_dir_all(keys::key_path(&home_l).unwrap().parent().unwrap()).unwrap();
    put_file(&home_l, &vec![7u8; (keys::KEY_FILE_MAX + 1) as usize]);
    assert!(matches!(keys::load(&home_l, db_l.conn()).unwrap(), KeyState::Unreadable(Unreadable::TooLarge)));

    // 빈 파일 → 풀 수 없음
    let (home_e, db_e) = home_db("keys-empty");
    std::fs::create_dir_all(keys::key_path(&home_e).unwrap().parent().unwrap()).unwrap();
    put_file(&home_e, b"");
    assert!(matches!(keys::load(&home_e, db_e.conn()).unwrap(), KeyState::Unreadable(Unreadable::Decrypt(_))));
}

/// 시험 쪽 DPAPI 감싸기(제품과 같은 엔트로피·플래그) — 풀리기는 하지만 블롭이 틀린 파일을 만든다.
fn dpapi_wrap(plain: &[u8]) -> Vec<u8> {
    use windows::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData};
    const ENTROPY: &[u8] = b"pcdeck/1/device-key";
    let input = CRYPT_INTEGER_BLOB { cbData: plain.len() as u32, pbData: plain.as_ptr().cast_mut() };
    let entropy = CRYPT_INTEGER_BLOB { cbData: ENTROPY.len() as u32, pbData: ENTROPY.as_ptr().cast_mut() };
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe { CryptProtectData(&input, None, Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out) }.unwrap();
    let v = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize) }.to_vec();
    unsafe {
        let _ = LocalFree(Some(HLOCAL(out.pbData.cast())));
    }
    v
}

/// 풀리지만 CNG 블롭이 아님 → BadBlob(길이 틀림 / 104바이트지만 magic·X·d 가 맞지 않음). 판정은 파일을 바꾸지 않는다.
#[test]
fn decrypts_but_bad_blob_is_unreadable() {
    let (home, db) = home_db("keys-badblob");
    keys::create_first(&home, db.conn(), "이 PC").unwrap();
    for (label, plain) in [("길이 50", vec![1u8; 50]), ("104바이트 쓰레기", vec![0xA5u8; 104])] {
        let wrapped = dpapi_wrap(&plain);
        put_file(&home, &wrapped);
        let st = keys::load(&home, db.conn()).unwrap();
        assert!(matches!(st, KeyState::Unreadable(Unreadable::BadBlob)), "{label}: {st:?}");
        assert_eq!(file_bytes(&home), wrapped, "{label}: 파일 그대로");
    }
}

/// 키 파일 경로는 데이터 폴더 아래만 — 시험 모드에서 운영 경로를 거부하는 `guard_path` 를 지난다.
#[test]
fn key_path_is_under_test_home() {
    let (home, _db) = home_db("keys-path");
    let p = keys::key_path(&home).unwrap();
    assert_eq!(p, home.root().join("keys").join("device.key"));
}

/// 파일 열기 지점: `peers/` 제품 소스에서 열기 호출은 `keys.rs` 의 `CreateFileW` 하나뿐(읽기는 R4 `runfiles::read_capped`).
#[test]
fn keys_rs_is_the_only_open_point_in_peers() {
    const PATTERNS: [&str; 7] =
        ["File::open(", "OpenOptions::new(", "fs::read(", "fs::write(", "read_to_string(", "CreateFileW(", "File::create("];
    fn count(text: &str) -> usize {
        text.lines()
            .take_while(|l| !l.trim_start().starts_with("#[cfg(test)]"))
            .filter(|l| !l.trim_start().starts_with("//"))
            .map(|l| PATTERNS.iter().filter(|p| l.contains(*p)).count())
            .sum()
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("peers");
    let mut found = std::collections::BTreeMap::new();
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "rs") {
                let n = count(&std::fs::read_to_string(&p).unwrap());
                if n > 0 {
                    found.insert(p.strip_prefix(&root).unwrap().display().to_string(), n);
                }
            }
        }
    }
    assert_eq!(found, [("keys.rs".to_owned(), 1)].into());
    assert_eq!(count("fn f() { let _ = std::fs::read(\"x\"); }\n"), 1, "대조군");
}
