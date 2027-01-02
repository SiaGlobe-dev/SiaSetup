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
    pub col_github: &'static str,
    pub col_check: &'static str,
    pub col_installed: &'static str,
    pub col_maturity: &'static str,
    pub bundle_label: &'static str,
    pub bundle_placeholder: &'static str,
    pub bundle_hint: &'static str,
    pub self_version: &'static str,
    pub folder: &'static str,
    pub change: &'static str,
    pub retry: &'static str,
    pub install: &'static str,
    pub installing: &'static str,
    pub stop: &'static str,
    pub stopping: &'static str,
    pub cancelled: &'static str,
    pub checking: &'static str,
    pub catalog_progress: &'static str,
    pub catalog_error: &'static str,
    pub ready: &'static str,
    pub all_current: &'static str,
    pub resumed_ready: &'static str,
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
    pub select_all: &'static str,
    pub deselect_all: &'static str,
    pub check_updates: &'static str,
    pub log_button: &'static str,
    pub log_window_title: &'static str,
    pub log_hint: &'static str,
    pub log_refresh: &'static str,
    pub log_empty: &'static str,
    pub log_read_error: &'static str,
}

pub fn t(l: Lang) -> &'static T {
    match l {
        Lang::Ru => &RU,
        Lang::En => &EN,
        Lang::Zh => &ZH,
    }
}

pub fn bundle_title(l: Lang, profile: &str) -> &'static str {
    match (profile, l) {
        ("plc", Lang::Ru) => "SiaSetup · Основные программы SiaPLC",
        ("plc", Lang::En) => "SiaSetup · Core SiaPLC Programs",
        ("plc", Lang::Zh) => "SiaSetup · 主要程序 SiaPLC",
        ("sys", Lang::Ru) => "SiaSetup · Системные утилиты SiaGlobe",
        ("sys", Lang::En) => "SiaSetup · SiaGlobe System Utilities",
        ("sys", Lang::Zh) => "SiaSetup · SiaGlobe 系统工具",
        ("user", Lang::Ru) => "SiaSetup · Пользовательские утилиты",
        ("user", Lang::En) => "SiaSetup · User Utilities",
        ("user", Lang::Zh) => "SiaSetup · 用户工具",
        ("siadesk", Lang::Ru) => "SiaSetup · Комплект CORE-SIADESK",
        ("siadesk", Lang::En) => "SiaSetup · CORE-SIADESK Bundle",
        ("siadesk", Lang::Zh) => "SiaSetup · CORE-SIADESK 套件",
        _ => "SiaSetup",
    }
}

pub fn window_title(l: Lang, profile: &str) -> String {
    let base = t(l).window_title.replacen("{}", env!("CARGO_PKG_VERSION"), 1);
    if matches!(profile, "base" | "" | "none") { base } else { format!("{} — {}", bundle_title(l, profile), base) }
}

pub fn self_version_label(l: Lang) -> String {
    t(l).self_version.replacen("{}", env!("CARGO_PKG_VERSION"), 1)
}

/// Короткая серая строка рядом с версией: какой источник сейчас приоритетен.
pub fn priority_label(l: Lang, checked: bool, site_first: bool) -> &'static str {
    match (l, checked, site_first) {
        (Lang::Ru, true, true) => "Приоритет: сайт",
        (Lang::Ru, true, false) => "Приоритет: GitHub",
        (Lang::Ru, false, _) => "Приоритет: …",
        (Lang::En, true, true) => "Priority: site",
        (Lang::En, true, false) => "Priority: GitHub",
        (Lang::En, false, _) => "Priority: …",
        (Lang::Zh, true, true) => "优先级：站点",
        (Lang::Zh, true, false) => "优先级：GitHub",
        (Lang::Zh, false, _) => "优先级：…",
    }
}

static RU: T = T {
    window_title: "SiaSetup {} — SiaGlobe © 2026 · Сайт: https://siaplc.ru · Разработчик: Elena Me · https://vk.ru/siaplc · Лицензия: MIT",
    subtitle: "Автономный установщик · приоритет источника выбирается автоматически",
    col_program: "Программа", col_purpose: "Для чего", col_stack: "Стек", col_version: "Store", col_github: "Версия GitHub", col_check: "Сверка", col_installed: "Установлена", col_maturity: "Готовность",
    bundle_label: "Комплект:", folder: "Папка установки:", change: "Изменить...", retry: "Повторить", install: "Установить выбранные ({})", installing: "Установка...",
    bundle_placeholder: "Укажите комплект программ",
    bundle_hint: "Укажите комплект программ — SiaSetup проверит доступные версии и папку установки.",
    self_version: "SiaSetup · установлена версия {}",
    stop: "Стоп", stopping: "Останавливаю установку…", cancelled: "Установка остановлена пользователем. Временные загрузки удалены; можно изменить выбор и запустить снова.",
    checking: "Проверяю актуальные версии на GitHub и в Sia Store…",
    catalog_progress: "Проверяю каталог GitHub: {} из {}…",
    catalog_error: "Каталог Sia Store недоступен — установка заблокирована. Проверьте сеть и нажмите «Повторить».",
    ready: "Отмечено программ: {}. Проверьте выбор и нажмите «Установить».",
    all_current: "Все выбранные программы актуальны.",
    resumed_ready: "SiaSetup обновлён и перезапущен. Других выбранных программ нет — отметьте нужные или закройте окно.",
    none_selected: "Отметьте хотя бы одну программу.",
    success: "Готово. Установлено: {}, уже было установлено: {}.",
    failed: "Установка не завершена: {}",
    step: "Шаг", of: "из", mb: "МБ",
    op_check: "Проверка зависимостей…", op_download_dep: "Скачивание компонента", op_install_dep: "Установка компонента",
    op_download_prog: "Скачивание программы", op_verify: "Проверка SHA-256", op_extract: "Распаковка архива", op_copy: "Установка файлов", op_done: "Завершение",
    browse_title: "Выберите базовую папку установки", busy_close: "Идёт установка. Чтобы прервать её, нажмите «Стоп».",
    select_all: "Выделить все", deselect_all: "Снять выделение", check_updates: "Проверить обновление программы",
    log_button: "Журнал установщика", log_window_title: "SiaSetup — Журнал установщика",
    log_hint: "Файл: {} · хранится только за текущий день", log_refresh: "Обновить",
    log_empty: "Журнал пока пуст.", log_read_error: "Не удалось прочитать журнал: {}",
};
static EN: T = T {
    window_title: "SiaSetup {} — SiaGlobe © 2026 · Website: https://siaplc.ru · Developer: Elena Me · https://vk.ru/siaplc · License: MIT",
    subtitle: "Standalone installer · download source priority selected automatically",
    col_program: "Program", col_purpose: "Purpose", col_stack: "Stack", col_version: "Store", col_github: "GitHub version", col_check: "Check", col_installed: "Installed", col_maturity: "Maturity",
    bundle_label: "Bundle:", folder: "Install folder:", change: "Browse...", retry: "Retry", install: "Install selected ({})", installing: "Installing...",
    bundle_placeholder: "Select a program bundle",
    bundle_hint: "Select a program bundle — SiaSetup will check available versions and the installation folder.",
    self_version: "SiaSetup · installed version {}",
    stop: "Stop", stopping: "Stopping installation…", cancelled: "Installation stopped by the user. Temporary downloads were removed; you can change the selection and start again.",
    checking: "Checking current versions on GitHub and in Sia Store…",
    catalog_progress: "Checking the GitHub catalog: {} of {}…",
    catalog_error: "The Sia Store catalogue is unavailable — installation is locked. Check the network and press Retry.",
    ready: "Programs checked: {}. Review the selection and press Install.",
    all_current: "All selected programs are up to date.",
    resumed_ready: "SiaSetup has been updated and restarted. No other programs were selected — choose the ones you need or close the window.",
    none_selected: "Select at least one program.",
    success: "Done. Installed: {}, already installed: {}.",
    failed: "Installation did not finish: {}",
    step: "Step", of: "of", mb: "MB",
    op_check: "Checking dependencies…", op_download_dep: "Downloading component", op_install_dep: "Installing component",
    op_download_prog: "Downloading program", op_verify: "Verifying SHA-256", op_extract: "Extracting archive", op_copy: "Installing files", op_done: "Finishing",
    browse_title: "Choose the installation base folder", busy_close: "Installation is running. Press Stop to cancel it.",
    select_all: "Select all", deselect_all: "Deselect all", check_updates: "Check for program updates",
    log_button: "Installer log", log_window_title: "SiaSetup — Installer log",
    log_hint: "File: {} · current day only", log_refresh: "Refresh",
    log_empty: "The log is empty.", log_read_error: "Could not read the log: {}",
};
static ZH: T = T {
    window_title: "SiaSetup {} — SiaGlobe © 2026 · 网站：https://siaplc.ru · 开发者：Elena Me · https://vk.ru/siaplc · 许可证：MIT",
    subtitle: "独立安装器 · 自动选择下载源优先级",
    col_program: "程序", col_purpose: "用途", col_stack: "技术栈", col_version: "Store", col_github: "GitHub 版本", col_check: "核对", col_installed: "已安装", col_maturity: "成熟度",
    bundle_label: "套件：", folder: "安装文件夹：", change: "更改...", retry: "重试", install: "安装所选 ({})", installing: "正在安装...",
    bundle_placeholder: "请选择程序套件",
    bundle_hint: "请选择程序套件 — SiaSetup 将检查可用版本和安装文件夹。",
    self_version: "SiaSetup · 已安装版本 {}",
    stop: "停止", stopping: "正在停止安装…", cancelled: "用户已停止安装。临时下载已删除；可以更改选择后重新开始。",
    checking: "正在检查 GitHub 和 Sia Store 中的最新版本…",
    catalog_progress: "正在检查 GitHub 目录：{} / {}…",
    catalog_error: "无法访问 Sia Store 目录，安装已锁定。请检查网络并点击“重试”。",
    ready: "已勾选程序：{}。请确认选择并点击“安装”。",
    all_current: "所有已选程序均为最新版本。",
    resumed_ready: "SiaSetup 已更新并重新启动。没有其他已选程序——请选择需要的程序或关闭窗口。",
    none_selected: "请至少选择一个程序。",
    success: "完成。已安装：{}，原本已安装：{}。",
    failed: "安装未完成：{}",
    step: "步骤", of: "/", mb: "MB",
    op_check: "正在检查依赖…", op_download_dep: "正在下载组件", op_install_dep: "正在安装组件",
    op_download_prog: "正在下载程序", op_verify: "正在校验 SHA-256", op_extract: "正在解压归档", op_copy: "正在安装文件", op_done: "正在收尾",
    browse_title: "选择安装基础文件夹", busy_close: "安装正在进行。要中止安装，请点击“停止”。",
    select_all: "全选", deselect_all: "取消选择", check_updates: "检查程序更新",
    log_button: "安装日志", log_window_title: "SiaSetup — 安装日志",
    log_hint: "文件：{} · 仅保留当天", log_refresh: "刷新",
    log_empty: "日志为空。", log_read_error: "无法读取日志：{}",
};

pub fn summary(lang: Lang, id: &str, original: &str) -> String {
    match lang {
        Lang::Ru => original.to_string(),
        Lang::En => match id {
            "SiaSetup" => "Standalone installer and manager of the SiaGlobe program bundle.".to_string(),
            "SiaPLC-FBD-Mini" => "Visual logic editor and program compiler for PLC and ESP32.".to_string(),
            "SiaPLC-HMI-Mini" => "Builder for touch and web control panels.".to_string(),
            "SiaPLC-Flasher" => "Quick USB flashing utility for ESP32-S3 controllers.".to_string(),
            "SiaPLC-Atlas" => "Reference for peripherals, pinouts and module compatibility.".to_string(),
            "SiaPLC-Map" => "Thematic diagram editor for clear product, project and team diagrams: cards, containers, roles, stages, arrows and labels; four themes and PNG/WebP/SVG/PDF export.".to_string(),
            "SiaPLC-AiStudio" => "AI assistant for generating circuits, scripts and diagnostics.".to_string(),
            "SiaAI-Status" => "Status monitor for local AI assistants and system notifications.".to_string(),
            "SiaBlank" => "Reference SiaGlobe application shell and interface standard demonstration.".to_string(),
            "SiaMirror" => "Backup mirror: the main source archives a folder and sends ZIP files to receivers; each receiver can store archives in a chosen folder, including an HDD.".to_string(),
            "SiaTaskRun" => "Local scheduler for tasks, scripts and voice reminders.".to_string(),
            "SiaEdit" => "Lightweight text and code editor for the ecosystem.".to_string(),
            "SiaMotion" => "Records a window to animated WebP and MP4 with sound.".to_string(),
            "SiaDeskClient" => "SiaDesk remote desktop client: address book, screen, input and clipboard.".to_string(),
            "SiaDeskServer" => "SiaDesk service console: access, screen capture, network, logs and clipboard.".to_string(),
            "SiaDeskService" => "Windows service for SiaDesk screen capture and remote input.".to_string(),
            "SiaDeskAndroid" => "SiaDesk mobile address book: computers, folders, search and quick connect.".to_string(),
            _ => original.to_string(),
        },
        Lang::Zh => match id {
            "SiaSetup" => "SiaGlobe 程序套件的独立安装器和管理器。".to_string(),
            "SiaPLC-FBD-Mini" => "用于 PLC 和 ESP32 的逻辑可视化编辑器与程序编译器。".to_string(),
            "SiaPLC-HMI-Mini" => "触摸屏和网页控制面板的构造器。".to_string(),
            "SiaPLC-Flasher" => "通过 USB 快速烧录 ESP32-S3 控制器的工具。".to_string(),
            "SiaPLC-Atlas" => "外设、引脚定义和模块兼容性参考手册。".to_string(),
            "SiaPLC-Map" => "主题图编辑器：用清晰图示呈现产品、项目和团队，支持卡片、容器、角色、阶段、箭头和标签，四套主题及 PNG/WebP/SVG/PDF 导出。".to_string(),
            "SiaPLC-AiStudio" => "用于生成电路图、脚本和诊断的 AI 助手。".to_string(),
            "SiaAI-Status" => "本地 AI 助手状态与系统通知监视器。".to_string(),
            "SiaBlank" => "SiaGlobe 参考应用外壳与界面标准演示。".to_string(),
            "SiaMirror" => "备份镜像：主来源归档文件夹并向接收机发送 ZIP，接收机可将归档保存到选定文件夹（包括 HDD）。".to_string(),
            "SiaTaskRun" => "本地任务、脚本与语音提醒调度器。".to_string(),
            "SiaEdit" => "生态系统轻量级文本与代码编辑器。".to_string(),
            "SiaMotion" => "将窗口录制为带声音的动画 WebP 和 MP4。".to_string(),
            "SiaDeskClient" => "SiaDesk 远程桌面客户端：地址簿、屏幕、输入和剪贴板。".to_string(),
            "SiaDeskServer" => "SiaDesk 服务控制台：访问、屏幕捕获、网络、日志和剪贴板。".to_string(),
            "SiaDeskService" => "SiaDesk 的 Windows 屏幕捕获与远程输入服务。".to_string(),
            "SiaDeskAndroid" => "SiaDesk 移动地址簿：计算机、文件夹、搜索和快速连接。".to_string(),
            _ => original.to_string(),
        },
    }
}

/// Короткий комментарий к первой строке SiaSetup: доступно обновление,
/// требуется установка в целевую папку или там уже лежит актуальная копия.
pub fn self_note(lang: Lang, state: &crate::app::SelfState) -> String {
    use crate::app::SelfState;
    match (lang, state) {
        (Lang::Ru, SelfState::UpdateAvailable { current, latest }) => format!(" · Обновление: {current} → {latest}."),
        (Lang::Ru, SelfState::InstallNeeded) => " · Установить в целевую папку.".to_string(),
        (Lang::Ru, SelfState::UpToDate) => " · Копия актуальна.".to_string(),
        (Lang::En, SelfState::UpdateAvailable { current, latest }) => format!(" · Update: {current} → {latest}."),
        (Lang::En, SelfState::InstallNeeded) => " · Install into target folder.".to_string(),
        (Lang::En, SelfState::UpToDate) => " · Target copy is current.".to_string(),
        (Lang::Zh, SelfState::UpdateAvailable { current, latest }) => format!(" · 更新：{current} → {latest}。"),
        (Lang::Zh, SelfState::InstallNeeded) => " · 需安装到目标文件夹。".to_string(),
        (Lang::Zh, SelfState::UpToDate) => " · 目标副本已最新。".to_string(),
    }
}

pub fn self_updated_suffix(lang: Lang) -> &'static str {
    match lang {
        Lang::Ru => " SiaSetup обновлён на месте — перезапустите его, чтобы работать с новой версией.",
        Lang::En => " SiaSetup was updated in place — restart it to run the new version.",
        Lang::Zh => " SiaSetup 已就地更新——请重新启动以使用新版本。",
    }
}

pub fn download_source(lang: Lang, source: &str, url: &str) -> String {
    match lang {
        Lang::Ru => format!("Источник загрузки: {source} · {url}"),
        Lang::En => format!("Download source: {source} · {url}"),
        Lang::Zh => format!("下载来源：{source} · {url}"),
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

pub fn dependencies_label(lang: Lang) -> &'static str {
    match lang { Lang::Ru => "Системные компоненты", Lang::En => "System components", Lang::Zh => "系统组件" }
}

pub fn dependency_name(_lang: Lang, dep: &crate::model::Dependency) -> String {
    match dep.kind.as_str() {
        "dotnet-desktop" => format!(".NET {} Desktop Runtime", dep.major.unwrap_or(0)),
        "webview2" => "WebView2 Runtime".to_string(),
        _ => dep.id.clone(),
    }
}

pub fn dependency_stack(_lang: Lang, dep: &crate::model::Dependency) -> &'static str {
    match dep.kind.as_str() {
        "dotnet-desktop" => ".NET Desktop · x64",
        "webview2" => "WebView2 · x64",
        _ => "Системный компонент",
    }
}

pub fn dependency_status(lang: Lang, installed: bool) -> &'static str {
    match (lang, installed) {
        (Lang::Ru, true) => "Установлена",
        (Lang::Ru, false) => "Не установлена (авто)",
        (Lang::En, true) => "Installed",
        (Lang::En, false) => "Not installed (auto)",
        (Lang::Zh, true) => "已安装",
        (Lang::Zh, false) => "未安装（自动）",
    }
}
