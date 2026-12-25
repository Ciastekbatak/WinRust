//! What AI coding tools leave behind: caches of their windows, downloaded updates, logs, folders in %TEMP%.
//! Only the places named here are touched. Chats, sign-ins, settings, memory, skills and worktrees live next to them and stay.
use super::*;

const DAY: u64 = 86400;
/// Their folders in %TEMP%: an agent can still be at work in one from this morning.
const TEMP_AGE: Duration = Duration::from_secs(DAY);
/// Claude Code's folder of one session: a session is often resumed a day or two later.
const SESSION_AGE: Duration = Duration::from_secs(3 * DAY);
const LOG_AGE: Duration = Duration::from_secs(7 * DAY);

/// An Electron program: its folder in %APPDATA%, the updater's in %LOCALAPPDATA%, how its exe name starts (lower case).
struct App { name: &'static str, data: &'static str, updater: &'static str, exe: &'static str }

const APPS: [App; 3] = [
    App { name: "Antigravity", data: "Antigravity", updater: "antigravity-updater", exe: "antigravity" },
    App { name: "T3 Code", data: "t3code-v2", updater: "t3code-updater", exe: "t3 code" },
    App { name: "Orca", data: "orca", updater: "orca-updater", exe: "orca.exe" }, // not OrcaSlicer.exe
];

/// Chromium builds these again. Not here: Local Storage, IndexedDB, Network (cookies), Session Storage, blob_storage.
const WEB_CACHES: [&str; 7] = ["Cache", "Code Cache", "GPUCache", "DawnGraphiteCache", "DawnWebGPUCache", "GrShaderCache", "ShaderCache"];

fn is_running(app: &App, running: &[String]) -> bool { running.iter().any(|n| n.starts_with(app.exe)) }

fn app_paths(app: &App, roam: &Path, local: &Path) -> Vec<PathBuf> {
    let data = roam.join(app.data);
    let mut roots = subdirs(&data.join("Partitions"), |_| true);
    roots.push(data);
    let mut v: Vec<PathBuf> = roots.iter().flat_map(|r| WEB_CACHES.map(|c| r.join(c))).collect();
    v.push(local.join(app.updater).join("pending")); // the installer beside it is what the next update is patched from
    v
}

/// Does this name in %TEMP% belong to one of the tools?
fn is_ai_temp(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["claude-", "codex-", "t3code", "antigravity-", "orca-"].iter().any(|p| n.starts_with(p))
}

/// Whole folders nobody touched for long enough. One new file keeps its folder complete: half a session is of no use.
fn temp_leftovers(temp: &Path) -> Vec<PathBuf> {
    let list = |d: &Path| fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>();
    let mut v: Vec<PathBuf> = list(temp).into_iter().filter(|p| p.file_name().is_some_and(|n| is_ai_temp(&n.to_string_lossy())) && older(p, TEMP_AGE)).collect();
    // %TEMP%\claude\<project>\<session>
    if !linked(temp) { v.extend(subdirs(&temp.join("claude"), |_| true).iter().flat_map(|p| subdirs(p, |_| true)).filter(|p| older(p, SESSION_AGE))); }
    v
}

/// The items, and the programs left out because they are running. `temp`: with their folders in %TEMP% (the full list has
/// all of %TEMP% as an item of its own).
pub(super) fn items(temp: bool) -> (Vec<Item>, Vec<&'static str>) {
    let var = |k: &str| env::var_os(k).map(PathBuf::from);
    let (Some(roam), Some(local), Some(home)) = (var("APPDATA"), var("LOCALAPPDATA"), var("USERPROFILE")) else { return (vec![], vec![]) };
    let running: Vec<String> = winrust_common::proc::list().into_iter().map(|p| p.1.to_lowercase()).collect();
    let (mut v, mut busy) = (vec![], vec![]);
    for a in &APPS {
        let paths: Vec<PathBuf> = app_paths(a, &roam, &local).into_iter().filter(|p| p.exists()).collect();
        if paths.is_empty() { continue; }
        if is_running(a, &running) { busy.push(a.name); continue; }
        v.push(Item { risk: Risk::Rebuild, how: How::Wipe, label: a.name.into(), note: t!("Кеш интерфейса и скачанные обновления. Чаты, вход и настройки не затрагиваются.", "UI cache and downloaded updates. Chats, sign-in and settings are not touched.", ja: "UI のキャッシュとダウンロード済みの更新です。チャット、サインイン、設定には影響しません。", pt: "Cache da interface e atualizações baixadas. Conversas, login e configurações não são afetados.", zh: "界面缓存和已下载的更新。不会影响聊天记录、登录状态和设置。", es: "Caché de la interfaz y actualizaciones descargadas. No se tocan los chats, el inicio de sesión ni la configuración.", de: "Oberflächen-Cache und heruntergeladene Updates. Chats, Anmeldung und Einstellungen bleiben unberührt.", fr: "Cache de l’interface et mises à jour téléchargées. Les discussions, la connexion et les paramètres ne sont pas concernés.", tr: "Arayüz önbelleği ve indirilen güncellemeler. Sohbetlere, oturuma ve ayarlara dokunulmaz.", tw: "介面快取與已下載的更新。不會影響聊天記錄、登入狀態與設定。", uk: "Кеш інтерфейсу та завантажені оновлення. Чати, вхід і налаштування не зачіпаються."), paths, bytes: 0, min_age: Duration::ZERO });
    }
    let logs = [local.join("claude-cli-nodejs/Cache"), home.join(".claude/debug"), home.join(".codex/log"), home.join(".codex/tmp/arg0"), home.join(".t3/userdata/logs")];
    v.push(Item { risk: Risk::Safe, how: How::Wipe, label: t!("Журналы Claude Code, Codex и T3 Code (старше 7 дней)", "Logs of Claude Code, Codex and T3 Code (older than 7 days)", ja: "Claude Code、Codex、T3 Code のログ (7 日以上前)", pt: "Logs do Claude Code, Codex e T3 Code (com mais de 7 dias)", zh: "Claude Code、Codex 和 T3 Code 的日志（超过 7 天）", es: "Registros de Claude Code, Codex y T3 Code (de más de 7 días)", de: "Protokolle von Claude Code, Codex und T3 Code (älter als 7 Tage)", fr: "Journaux de Claude Code, Codex et T3 Code (de plus de 7 jours)", tr: "Claude Code, Codex ve T3 Code günlükleri (7 günden eski)", tw: "Claude Code、Codex 與 T3 Code 的記錄檔（超過 7 天）", uk: "Журнали Claude Code, Codex і T3 Code (старші за 7 днів)").into(),
        note: t!("Нужны только для поиска ошибок. История чатов хранится отдельно и остаётся.", "Only needed to look into errors. The chat history is kept elsewhere and stays.", ja: "エラーの調査にのみ必要です。チャット履歴は別の場所にあり、そのまま残ります。", pt: "Só servem para investigar erros. O histórico de conversas fica em outro lugar e é mantido.", zh: "仅用于排查错误。聊天记录保存在别处，会保留。", es: "Solo sirven para investigar errores. El historial de chats se guarda aparte y se conserva.", de: "Nur zur Fehlersuche nötig. Der Chatverlauf liegt woanders und bleibt erhalten.", fr: "Utiles seulement pour analyser des erreurs. L’historique des discussions est stocké ailleurs et reste.", tr: "Yalnızca hataları incelemek için gerekli. Sohbet geçmişi ayrı tutulur ve kalır.", tw: "僅用於排查錯誤。聊天記錄存放在別處，會保留。", uk: "Потрібні лише для пошуку помилок. Історія чатів зберігається окремо й залишається."), paths: logs.into(), bytes: 0, min_age: LOG_AGE });
    if temp && let Some(t) = var("TEMP") {
        v.push(Item { risk: Risk::Safe, how: How::Remove, label: t!("Временные папки ИИ-инструментов", "Temporary folders of AI tools", ja: "AI ツールの一時フォルダー", pt: "Pastas temporárias de ferramentas de IA", zh: "AI 工具的临时文件夹", es: "Carpetas temporales de herramientas de IA", de: "Temporäre Ordner von KI-Werkzeugen", fr: "Dossiers temporaires des outils d’IA", tr: "Yapay zekâ araçlarının geçici klasörleri", tw: "AI 工具的暫存資料夾", uk: "Тимчасові теки ШІ-інструментів").into(),
            note: t!("Остались от агентов в %TEMP%. Папки, где что-то менялось за последний день (у сеансов Claude Code за три), остаются.", "Left behind by agents in %TEMP%. Folders changed within the last day (three for Claude Code sessions) stay.", ja: "エージェントが %TEMP% に残したものです。過去 1 日以内 (Claude Code のセッションは 3 日以内) に変更されたフォルダーは残ります。", pt: "Deixadas por agentes em %TEMP%. Pastas alteradas no último dia (três para sessões do Claude Code) ficam.", zh: "代理遗留在 %TEMP% 中的内容。最近一天内（Claude Code 会话为三天）有改动的文件夹会保留。", es: "Las dejaron los agentes en %TEMP%. Se conservan las carpetas modificadas en el último día (tres para las sesiones de Claude Code).", de: "Von Agenten in %TEMP% zurückgelassen. Ordner, die am letzten Tag geändert wurden (bei Claude-Code-Sitzungen drei Tage), bleiben.", fr: "Laissés par des agents dans %TEMP%. Les dossiers modifiés depuis moins d’un jour (trois pour les sessions Claude Code) restent.", tr: "Ajanların %TEMP% içinde bıraktıkları. Son bir günde (Claude Code oturumlarında üç günde) değişen klasörler kalır.", tw: "代理程式遺留在 %TEMP% 的內容。最近一天內（Claude Code 工作階段為三天）有變動的資料夾會保留。", uk: "Залишилися від агентів у %TEMP%. Теки, де щось змінювалося за останній день (для сеансів Claude Code за три), залишаються."), paths: temp_leftovers(&t), bytes: 0, min_age: TEMP_AGE });
    }
    (v, busy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_caches_and_the_downloaded_update_are_taken() {
        for a in &APPS {
            for p in app_paths(a, Path::new(r"C:\r"), Path::new(r"C:\l")) {
                let name = p.file_name().unwrap().to_str().unwrap();
                assert!(WEB_CACHES.contains(&name) || name == "pending", "{}", p.display());
            }
        }
    }

    #[test]
    fn running_programs_are_told_by_their_exe() {
        let on = |i: usize, exe: &str| is_running(&APPS[i], &[exe.to_lowercase()]);
        assert!(on(0, "Antigravity.exe") && on(1, "T3 Code (Beta).exe") && on(2, "Orca.exe"));
        assert!(!on(2, "OrcaSlicer.exe") && !on(1, "t3.exe"));
    }

    #[test]
    fn temp_names_of_the_tools() {
        for n in ["claude-config-KTziZn", "codex-artifact-session-mJWDJ9", "t3code", "Orca-x"] { assert!(is_ai_temp(n), "{n}"); }
        // `claude` holds the live sessions and is looked into, never taken whole
        for n in ["claude", "codexit", "graft-codex", "orchid", "Temp"] { assert!(!is_ai_temp(n), "{n}"); }
    }

    #[test]
    fn fresh_folders_stay() {
        let d = env::temp_dir().join(format!("rs-du-test-ai-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        for s in ["claude-x", "claude/project/session"] { fs::create_dir_all(d.join(s)).unwrap(); }
        assert!(temp_leftovers(&d).is_empty());
        fs::remove_dir_all(&d).unwrap();
    }
}
