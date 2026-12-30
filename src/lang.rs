/* MIT License · Copyright (c) 2026 Elena Me, SiaGlobe, SiaPLC. Source: https://siaplc.ru · Part of SIA GLOBE Ecosystem. · MANIFEST-CODE-MIT */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang { Ru, En, Zh }

pub struct T {
    pub window_title: &'static str,
    pub subtitle: &'static str,
    pub col_program: &'static str,
    pub col_purpose: &'static str,
    pub col_stack: &'static str,
    pub col_version: &'static str,
    pub col_maturity: &'static str,
    pub folder: &'static str,
    pub change: &'static str,
    pub retry: &'static str,
    pub install: &'static str,
    pub installing: &'static str,
    pub checking: &'static str,
    pub catalog_error: &'static str,
    pub ready: &'static str,
    pub none_selected: &'static str,
    pub success: &'static str,
    pub failed: &'static str,
    pub step: &'static str,
    pub of: &'static str,
    pub mb: &'static str,
    pub op_check: &'static str,
    pub op_download_dep: &'static str,
    pub op_install_dep: &'static str,
    pub op_download_prog: &'static str,
    pub op_verify: &'static str,
    pub op_extract: &'static str,
    pub op_copy: &'static str,
    pub op_done: &'static str,
    pub browse_title: &'static str,
    pub busy_close: &'static str,
}

pub fn t(l: Lang) -> &'static T {
    match l {
        Lang::Ru => &RU,
        Lang::En => &EN,
        Lang::Zh => &ZH,
    }
}

static RU: T = T {
    window_title: "SiaSetup — установка программ SiaGlobe",
    subtitle: "Автономный установщик · актуальные версии из Sia Store",
    col_program: "Программа", col_purpose: "Для чего", col_stack: "Стек", col_version: "Версия", col_maturity: "Готовность",
    folder: "Папка установки:", change: "Изменить...", retry: "Повторить", install: "Установить выбранные ({})", installing: "Установка...",
    checking: "Проверяю актуальные версии в Sia Store…",
    catalog_error: "Каталог Sia Store недоступен — установка заблокирована. Проверьте сеть и нажмите «Повторить».",
    ready: "Отмечено программ: {}. Проверьте выбор и нажмите «Установить».",
    none_selected: "Отметьте хотя бы одну программу.",
    success: "Готово. Установлено: {}, уже было установлено: {}.",
    failed: "Установка не завершена: {}",
    step: "Шаг", of: "из", mb: "МБ",
    op_check: "Проверка зависимостей…", op_download_dep: "Скачивание компонента", op_install_dep: "Установка компонента",
    op_download_prog: "Скачивание программы", op_verify: "Проверка SHA-256", op_extract: "Распаковка архива", op_copy: "Установка файлов", op_done: "Завершение",
    browse_title: "Выберите базовую папку установки", busy_close: "Дождитесь завершения установки: файлы ещё записываются.",
};
static EN: T = T {
    window_title: "SiaSetup — install SiaGlobe programs",
    subtitle: "Standalone installer · current versions from Sia Store",
    col_program: "Program", col_purpose: "Purpose", col_stack: "Stack", col_version: "Version", col_maturity: "Maturity",
    folder: "Install folder:", change: "Browse...", retry: "Retry", install: "Install selected ({})", installing: "Installing...",
    checking: "Checking current versions in Sia Store…",
    catalog_error: "The Sia Store catalogue is unavailable — installation is locked. Check the network and press Retry.",
    ready: "Programs checked: {}. Review the selection and press Install.",
    none_selected: "Select at least one program.",
    success: "Done. Installed: {}, already installed: {}.",
    failed: "Installation did not finish: {}",
    step: "Step", of: "of", mb: "MB",
    op_check: "Checking dependencies…", op_download_dep: "Downloading component", op_install_dep: "Installing component",
    op_download_prog: "Downloading program", op_verify: "Verifying SHA-256", op_extract: "Extracting archive", op_copy: "Installing files", op_done: "Finishing",
    browse_title: "Choose the installation base folder", busy_close: "Wait for installation to finish: files are still being written.",
};
static ZH: T = T {
    window_title: "SiaSetup — 安装 SiaGlobe 程序",
    subtitle: "独立安装器 · 从 Sia Store 获取最新版本",
    col_program: "程序", col_purpose: "用途", col_stack: "技术栈", col_version: "版本", col_maturity: "成熟度",
    folder: "安装文件夹：", change: "更改...", retry: "重试", install: "安装所选 ({})", installing: "正在安装...",
    checking: "正在检查 Sia Store 中的最新版本…",
    catalog_error: "无法访问 Sia Store 目录，安装已锁定。请检查网络并点击“重试”。",
    ready: "已勾选程序：{}。请确认选择并点击“安装”。",
    none_selected: "请至少选择一个程序。",
    success: "完成。已安装：{}，原本已安装：{}。",
    failed: "安装未完成：{}",
    step: "步骤", of: "/", mb: "MB",
    op_check: "正在检查依赖…", op_download_dep: "正在下载组件", op_install_dep: "正在安装组件",
    op_download_prog: "正在下载程序", op_verify: "正在校验 SHA-256", op_extract: "正在解压归档", op_copy: "正在安装文件", op_done: "正在收尾",
    browse_title: "选择安装基础文件夹", busy_close: "请等待安装完成：文件仍在写入。",
};

pub fn summary(lang: Lang, id: &str, original: &str) -> String {
    match lang {
        Lang::Ru => original.to_string(),
        Lang::En => match id {
            "SiaPLC-FBD-Mini" => "Visual logic editor and program compiler for PLC and ESP32.".to_string(),
            "SiaPLC-HMI-Mini" => "Builder for touch and web control panels.".to_string(),
            "SiaPLC-Flasher" => "Quick USB flashing utility for ESP32-S3 controllers.".to_string(),
            "SiaPLC-Atlas" => "Reference for peripherals, pinouts and module compatibility.".to_string(),
            "SiaPLC-AiStudio" => "AI assistant for generating circuits, scripts and diagnostics.".to_string(),
            _ => original.to_string(),
        },
        Lang::Zh => match id {
            "SiaPLC-FBD-Mini" => "用于 PLC 和 ESP32 的逻辑可视化编辑器与程序编译器。".to_string(),
            "SiaPLC-HMI-Mini" => "触摸屏和网页控制面板的构造器。".to_string(),
            "SiaPLC-Flasher" => "通过 USB 快速烧录 ESP32-S3 控制器的工具。".to_string(),
            "SiaPLC-Atlas" => "外设、引脚定义和模块兼容性参考手册。".to_string(),
            "SiaPLC-AiStudio" => "用于生成电路图、脚本和诊断的 AI 助手。".to_string(),
            _ => original.to_string(),
        },
    }
}

pub fn maturity(lang: Lang, original: &str) -> String {
    match lang {
        Lang::Ru => original.to_string(),
        Lang::En => match original {
            "Базовый функционал готов" => "Core features ready".to_string(),
            "Полностью реализована" => "Fully implemented".to_string(),
            "В активной разработке" => "In active development".to_string(),
            _ => original.to_string(),
        },
        Lang::Zh => match original {
            "Базовый функционал готов" => "基础功能已就绪".to_string(),
            "Полностью реализована" => "已完整实现".to_string(),
            "В активной разработке" => "积极开发中".to_string(),
            _ => original.to_string(),
        },
    }
}
