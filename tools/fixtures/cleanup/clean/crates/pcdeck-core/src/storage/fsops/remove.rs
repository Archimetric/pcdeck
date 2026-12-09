// 양성 대조군 — 허구 입력. 삭제 호출 유일 위치: 모든 삭제 계열이 여기서만 허용된다.
use windows::Win32::Storage::FileSystem::{
    DeleteFileW, FileDispositionInfoEx, RemoveDirectoryW, SetFileInformationByHandle, FILE_DISPOSITION_FLAG_DELETE,
};

pub struct RegenerableProof {
    path: String,
    file_id: u64,
}

impl RegenerableProof {
    pub fn path(&self) -> &str {
        &self.path
    }
}

pub struct VerifiedDuplicateProof(u64);
pub struct PurgeProof(u64);

pub fn remove_regenerable(proof: RegenerableProof) {
    let _ = proof.file_id;
    let _ = std::fs::remove_file(proof.path());
    let _ = std::fs::remove_dir(proof.path());
}

pub fn remove_verified_duplicate(_proof: VerifiedDuplicateProof) {
    let _ = (DeleteFileW, RemoveDirectoryW, FILE_DISPOSITION_FLAG_DELETE);
}

pub fn purge_quarantined(_proof: PurgeProof) {
    let _ = (SetFileInformationByHandle, FileDispositionInfoEx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proof_path() {
        let p = RegenerableProof { path: "x".into(), file_id: 1 };
        assert_eq!(p.path(), "x");
    }
}
