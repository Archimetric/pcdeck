// 양성 대조군 — 허구 입력. 화면 코드는 IPC 이름만 쓴다.
export function purge() {
  return window.ipc.invoke("quarantine.purge", {});
}
