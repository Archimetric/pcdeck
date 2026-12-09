//! 카탈로그 열거형의 IF-09 이름 — 화면이 범주 줄·몫 배지를 고를 때 쓰는 닫힌 문자열.

use super::{Category, ItemScope};

impl Category {
    pub const ALL: [Category; 15] = [
        Category::Perf,
        Category::Gpu,
        Category::Power,
        Category::Ux,
        Category::Service,
        Category::Privacy,
        Category::Ai,
        Category::CustomDesktop,
        Category::CustomShell,
        Category::CustomGame,
        Category::CustomSystem,
        Category::ToolStartup,
        Category::ToolTask,
        Category::ToolApp,
        Category::ToolCleanup,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Category::Perf => "perf",
            Category::Gpu => "gpu",
            Category::Power => "power",
            Category::Ux => "ux",
            Category::Service => "service",
            Category::Privacy => "privacy",
            Category::Ai => "ai",
            Category::CustomDesktop => "custom_desktop",
            Category::CustomShell => "custom_shell",
            Category::CustomGame => "custom_game",
            Category::CustomSystem => "custom_system",
            Category::ToolStartup => "tool_startup",
            Category::ToolTask => "tool_task",
            Category::ToolApp => "tool_app",
            Category::ToolCleanup => "tool_cleanup",
        }
    }

    pub fn parse(s: &str) -> Option<Category> {
        Category::ALL.into_iter().find(|c| c.as_str() == s)
    }
}

impl ItemScope {
    pub fn as_str(self) -> &'static str {
        match self {
            ItemScope::User => "user",
            ItemScope::Machine => "machine",
            ItemScope::Mixed => "mixed",
        }
    }
}
