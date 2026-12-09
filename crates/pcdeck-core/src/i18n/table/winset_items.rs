//! Windows 설정 **항목별** 문구 (R9-T5 — IF-12 `text`·`recommended.reason_key`). 키 = `item.<항목 키>.<name|desc|loss|revert|why>`.
//!
//! 내용 근거는 각 항목의 Microsoft 문서(`docs/r9/R9-ITEMS.md`)이고, 문서가 적지 않은 것(예: 색 모드의 0/1 방향)은 문구에서 단정하지 않는다.
//! 영어는 한국어와 같은 뜻이다 — 줄어드는 기능·접근성 안내를 약하게 바꾸지 않는다. 비교 대상 앱의 문구는 보지도 옮기지도 않았다(D-6).

use crate::i18n::text::{Text, t};

pub const ENTRIES: &[Text] = &[
    // P-05 키 반복 지연·속도
    t("item.perf.keyboard_repeat_delay.name", "키 반복 시작 지연", "Key repeat delay"),
    t("item.perf.keyboard_repeat_delay.desc", "키를 누르고 있을 때 반복 입력이 시작되기까지의 시간입니다. 0(약 0.25초)~3(약 1초), 작을수록 빨리 반복됩니다. 실제 시간은 키보드에 따라 다릅니다.", "How long a held key waits before it starts repeating. 0 (about 0.25 s) to 3 (about 1 s); lower repeats sooner. The actual time depends on the keyboard."),
    t("item.perf.keyboard_repeat_delay.revert", "변경 기록에서 [되돌리기] 를 누르면 바꾸기 전 값으로 돌아갑니다. 제어판 > 키보드에서도 바꿀 수 있습니다.", "Press Undo in the change history to restore the previous value. You can also change it in Control Panel > Keyboard."),
    t("item.perf.keyboard_repeat_speed.name", "키 반복 속도", "Key repeat rate"),
    t("item.perf.keyboard_repeat_speed.desc", "키를 누르고 있을 때 반복되는 빠르기입니다. 0(초당 약 2.5회)~31(초당 약 30회), 클수록 빠릅니다. 실제 빠르기는 키보드에 따라 다릅니다.", "How fast a held key repeats. 0 (about 2.5 per second) to 31 (about 30 per second); higher is faster. The actual rate depends on the keyboard."),
    t("item.perf.keyboard_repeat_speed.revert", "변경 기록에서 [되돌리기] 를 누르면 바꾸기 전 값으로 돌아갑니다. 제어판 > 키보드에서도 바꿀 수 있습니다.", "Press Undo in the change history to restore the previous value. You can also change it in Control Panel > Keyboard."),
    // P-06 접근성 단축키
    t("item.perf.accessibility_hotkeys.name", "고정 키·필터 키·토글 키 단축키", "Sticky Keys, Filter Keys and Toggle Keys shortcuts"),
    t("item.perf.accessibility_hotkeys.desc", "Shift 5번(고정 키), 오른쪽 Shift 8초(필터 키), Num Lock 8초(토글 키)로 그 기능이 켜지는 단축키입니다. 끄면 게임 중에 실수로 켜지지 않습니다. 기능 자체와 다른 설정은 그대로 둡니다.", "Shortcuts that turn these features on: Shift five times (Sticky Keys), right Shift for 8 seconds (Filter Keys), Num Lock for 8 seconds (Toggle Keys). Turning them off stops accidental activation, for example in games. The features themselves and their other settings stay as they are."),
    t("item.perf.accessibility_hotkeys.loss", "고정 키·필터 키·토글 키를 단축키로 켜는 사람은 끄지 마세요 — 끄면 그 키 동작으로 켤 수 없고 Windows 설정의 접근성 화면에서 켜야 합니다.", "If you turn on Sticky Keys, Filter Keys or Toggle Keys with these shortcuts, leave this on — once off, those key presses no longer turn them on and you must use the Accessibility page in Windows Settings."),
    t("item.perf.accessibility_hotkeys.revert", "변경 기록에서 [되돌리기] 를 누르면 세 단축키가 바꾸기 전 상태로 돌아갑니다. Windows 설정 > 접근성 > 키보드에서도 켤 수 있습니다.", "Press Undo in the change history to restore all three shortcuts. You can also turn them on in Windows Settings > Accessibility > Keyboard."),
    // U-02 메뉴 표시 지연
    t("item.ux.menu_show_delay.name", "하위 메뉴 표시 지연", "Submenu display delay"),
    t("item.ux.menu_show_delay.desc", "마우스를 하위 메뉴 항목에 올렸을 때 메뉴가 열리기까지 기다리는 시간(밀리초)입니다. 작을수록 빨리 열립니다.", "How long, in milliseconds, Windows waits before opening a submenu when the pointer is over it. Lower opens sooner."),
    t("item.ux.menu_show_delay.revert", "변경 기록에서 [되돌리기] 를 누르면 바꾸기 전 값으로 돌아갑니다.", "Press Undo in the change history to restore the previous value."),
    // U-03 시작 메뉴 최근 파일
    t("item.ux.start_recent_files.name", "최근 연 파일 표시(시작·점프 목록·탐색기)", "Show recently opened files (Start, jump lists, File Explorer)"),
    t("item.ux.start_recent_files.desc", "시작 메뉴의 추천 파일, 작업 표시줄 점프 목록, 파일 탐색기의 최근 파일 목록입니다. 시작 메뉴는 다시 열 때 반영됩니다. 시작 메뉴 “추천” 칸 전체를 숨기는 것은 아닙니다.", "Recommended files in Start, taskbar jump lists and File Explorer's recent files. Start reflects the change the next time you open it. This does not hide the whole Recommended section of Start."),
    t("item.ux.start_recent_files.loss", "끄면 최근 연 파일을 시작 메뉴·점프 목록·탐색기에서 바로 다시 열 수 없습니다.", "When off, you cannot reopen recent files from Start, jump lists or File Explorer."),
    t("item.ux.start_recent_files.revert", "변경 기록에서 [되돌리기] 를 누르면 바꾸기 전 값으로 돌아갑니다. Windows 설정 > 개인 설정 > 시작에서도 바꿀 수 있습니다.", "Press Undo in the change history to restore the previous value. You can also change it in Windows Settings > Personalization > Start."),
    // U-05 UI 효과
    t("item.ux.ui_effects.name", "UI 효과·화면 안 애니메이션", "UI effects and in-window animations"),
    t("item.ux.ui_effects.desc", "메뉴·도구 설명·목록이 미끄러지거나 서서히 나타나는 효과 전체와, 앱 화면 안의 애니메이션입니다. 끄면 화면이 바로 바뀝니다. 창 그림자 전체는 이 항목이 바꾸지 않습니다.", "All slide and fade effects for menus, tooltips and lists, plus animations inside app windows. When off, the screen changes instantly. This does not change window shadows."),
    t("item.ux.ui_effects.loss", "끄면 메뉴 페이드·미끄러짐 같은 효과와 앱 안의 움직이는 효과가 보이지 않습니다.", "When off, menu fades and slides and moving effects inside apps are not shown."),
    t("item.ux.ui_effects.revert", "변경 기록에서 [되돌리기] 를 누르면 두 설정이 바꾸기 전 상태로 돌아갑니다. Windows 설정 > 접근성 > 시각 효과에서도 바꿀 수 있습니다.", "Press Undo in the change history to restore both settings. You can also change them in Windows Settings > Accessibility > Visual effects."),
    // S-05 입력·필기 개인화
    t("item.privacy.inking_typing_personalization.name", "입력·필기 개인화", "Inking and typing personalization"),
    t("item.privacy.inking_typing_personalization.desc", "Windows 가 내가 입력하고 쓴 글씨를 모아 나만의 단어 목록을 만들고 인식을 개선하는 기능입니다. 끄면 그 자동 수집을 막습니다.", "Windows collects what you type and handwrite to build a personal word list and improve recognition. Turning it off stops that automatic collection."),
    t("item.privacy.inking_typing_personalization.loss", "끄면 필기·입력 인식이 내 단어에 맞춰지지 않습니다.", "When off, handwriting and typing recognition no longer adapts to your words."),
    t("item.privacy.inking_typing_personalization.revert", "변경 기록에서 [되돌리기] 를 누르면 바꾸기 전 값으로 돌아갑니다. Windows 설정 > 개인 정보 및 보안 > 진단 및 의견에서도 바꿀 수 있습니다.", "Press Undo in the change history to restore the previous value. You can also change it in Windows Settings > Privacy & security > Diagnostics & feedback."),
    t("item.privacy.inking_typing_personalization.why", "입력·필기 내용의 자동 수집을 줄이고, 줄어드는 것은 인식 맞춤뿐입니다.", "It reduces automatic collection of what you type and write; you only lose recognition tuned to you."),
    // S-01 피드백 빈도(사용자 몫)
    t("item.privacy.feedback_frequency.name", "Windows 의견 요청 빈도", "Windows feedback request frequency"),
    t("item.privacy.feedback_frequency.desc", "Windows 가 의견을 물어보는 빈도입니다(자동 / 안 물음 / 항상). 진단 데이터 수준은 바꾸지 않습니다 — 그것은 PC 전체 설정입니다.", "How often Windows asks for your feedback (automatic / never / always). This does not change the diagnostic data level, which is a whole-PC setting."),
    t("item.privacy.feedback_frequency.loss", "“안 물음” 이면 Windows 의 의견 요청 알림이 뜨지 않습니다.", "With “never”, Windows feedback request notifications do not appear."),
    t("item.privacy.feedback_frequency.revert", "변경 기록에서 [되돌리기] 를 누르면 바꾸기 전 값으로 돌아갑니다. Windows 설정 > 개인 정보 및 보안 > 진단 및 의견에서도 바꿀 수 있습니다.", "Press Undo in the change history to restore the previous value. You can also change it in Windows Settings > Privacy & security > Diagnostics & feedback."),
    t("item.privacy.feedback_frequency.why", "작업 중에 끼어드는 의견 요청 알림을 없애고, 다른 기능은 줄어들지 않습니다.", "It removes feedback prompts that interrupt your work, and no other feature is reduced."),
    // C-14 색 모드
    t("item.custom_desktop.color_mode.name", "색 모드(어둡게·밝게)", "Color mode (dark or light)"),
    t("item.custom_desktop.color_mode.desc", "앱과 Windows(작업 표시줄·시작 메뉴)의 색 모드입니다. 둘 다 어둡게, 둘 다 밝게, 또는 한쪽만 어둡게 고를 수 있습니다.", "Color mode for apps and for Windows (taskbar and Start). Choose dark for both, light for both, or dark for only one of them."),
    t("item.custom_desktop.color_mode.revert", "변경 기록에서 [되돌리기] 를 누르면 바꾸기 전 색 모드로 돌아갑니다. Windows 설정 > 개인 설정 > 색에서도 바꿀 수 있습니다.", "Press Undo in the change history to restore the previous color mode. You can also change it in Windows Settings > Personalization > Colors."),
    // C-15 투명 효과
    t("item.custom_desktop.transparency.name", "투명 효과", "Transparency effects"),
    t("item.custom_desktop.transparency.desc", "작업 표시줄·시작 메뉴·일부 창 바탕이 비쳐 보이는 효과입니다.", "See-through backgrounds on the taskbar, Start and some windows."),
    t("item.custom_desktop.transparency.revert", "변경 기록에서 [되돌리기] 를 누르면 바꾸기 전 값으로 돌아갑니다. Windows 설정 > 개인 설정 > 색에서도 바꿀 수 있습니다.", "Press Undo in the change history to restore the previous value. You can also change it in Windows Settings > Personalization > Colors."),
    // C-21 창 배치
    t("item.custom_shell.window_arranging.name", "창 배치(끌어서 붙이기·맞추기)", "Window arrangement (drag to dock and snap)"),
    t("item.custom_shell.window_arranging.desc", "창을 화면 가장자리로 끌면 붙고, 위·아래 가장자리로 크기를 바꾸면 세로로 늘어나는 기능 묶음입니다.", "The group of features that dock a window when you drag it to a screen edge and stretch it vertically when you resize it to the top or bottom edge."),
    t("item.custom_shell.window_arranging.loss", "끄면 창을 가장자리로 끌어도 붙지 않고, 끌어서 세로로 최대화하는 것도 동작하지 않습니다.", "When off, dragging a window to an edge does not dock it, and dragging to maximize vertically does not work."),
    t("item.custom_shell.window_arranging.revert", "변경 기록에서 [되돌리기] 를 누르면 바꾸기 전 값으로 돌아갑니다. Windows 설정 > 시스템 > 멀티태스킹에서도 바꿀 수 있습니다.", "Press Undo in the change history to restore the previous value. You can also change it in Windows Settings > System > Multitasking."),
    // C-23 파일 확장자
    t("item.custom_shell.file_extensions.name", "파일 확장자 보이기", "Show file name extensions"),
    t("item.custom_shell.file_extensions.desc", "파일 이름 끝의 형식(.txt·.exe 같은)을 탐색기에 보입니다. 열려 있는 탐색기 창은 새로 열면 반영됩니다.", "Shows the type at the end of file names (such as .txt or .exe) in File Explorer. Open File Explorer windows reflect it when opened again."),
    t("item.custom_shell.file_extensions.revert", "변경 기록에서 [되돌리기] 를 누르면 바꾸기 전 값으로 돌아갑니다. 탐색기 > 보기 > 표시에서도 바꿀 수 있습니다.", "Press Undo in the change history to restore the previous value. You can also change it in File Explorer > View > Show."),
    // C-24 숨김 파일
    t("item.custom_shell.hidden_files.name", "숨김 파일·폴더 보이기", "Show hidden files and folders"),
    t("item.custom_shell.hidden_files.desc", "숨김 속성이 있는 파일·폴더를 탐색기에 보입니다. 보호된 운영 체제 파일은 계속 숨겨 둡니다. 열려 있는 탐색기 창은 새로 열면 반영됩니다.", "Shows files and folders marked hidden in File Explorer. Protected operating system files stay hidden. Open File Explorer windows reflect it when opened again."),
    t("item.custom_shell.hidden_files.revert", "변경 기록에서 [되돌리기] 를 누르면 바꾸기 전 값으로 돌아갑니다. 탐색기 > 보기 > 표시에서도 바꿀 수 있습니다.", "Press Undo in the change history to restore the previous value. You can also change it in File Explorer > View > Show."),
];
