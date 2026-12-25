//! What building Rust projects leaves behind: every target folder on the drive, cargo's downloads, sccache.
use super::*;

const HOUR: u64 = 3600;
/// Target folders unused for this long are picked by default, newer ones only when chosen.
const IDLE: u64 = 7 * 24 * HOUR;

/// Seconds since cargo last wrote into this target folder. Its folders change when a crate in them is built, so the many
/// files need no look. None: the time cannot be read, or lies in the future.
fn unused_for(target: &Path) -> Option<u64> {
    fn newest(p: &Path, deeper: u8) -> Option<SystemTime> {
        let own = p.metadata().ok()?.modified().ok()?;
        // target\<triple>\debug\deps is the deepest folder worth a look; what is inside deps and the like is not
        let inner = if deeper == 0 { vec![] } else { subdirs(p, |_| true) };
        Some(inner.iter().filter_map(|d| newest(d, if is_unit_dir(d) { 0 } else { deeper - 1 })).fold(own, SystemTime::max))
    }
    newest(target, 3)?.elapsed().ok().map(|e| e.as_secs())
}

fn is_unit_dir(p: &Path) -> bool { p.file_name().is_some_and(|n| ["deps", ".fingerprint", "build", "incremental", "examples", "doc", "package"].iter().any(|d| n == *d)) }

/// While cargo runs, a folder used today may be the one it is building into.
fn in_use(secs: u64, cargo: bool) -> bool { secs < if cargo { 24 * HOUR } else { HOUR } }

/// Folders cargo marked as its own (`.rustc_info.json`), whatever their name: CARGO_TARGET_DIR can point anywhere. Outermost only.
fn target_ids(recs: &HashMap<u32, Rec>) -> HashSet<u32> {
    let all: HashSet<u32> = recs.values().filter(|r| !r.dir && r.name.eq_ignore_ascii_case(".rustc_info.json")).map(|r| r.parent).filter(|&p| p != ROOT).collect();
    let nested = |id: u32| {
        let mut p = recs.get(&id).map_or(ROOT, |r| r.parent);
        for _ in 0..128 {
            if all.contains(&p) { return true; }
            if p == ROOT { break; }
            p = recs.get(&p).map_or(ROOT, |r| r.parent);
        }
        false
    };
    all.iter().copied().filter(|&id| !nested(id)).collect()
}

/// Cargo's own mark and a second one: a folder with only a stray file of that name is not a target folder.
fn is_target(p: &Path) -> bool {
    p.join(".rustc_info.json").is_file() && fs::read_to_string(p.join("CACHEDIR.TAG")).is_ok_and(|t| t.contains("cargo")) && !p.join("Cargo.toml").exists()
}

/// Right before deleting: still a target folder, and no build has started in it since the list was made.
pub(super) fn still_unused(p: &Path) -> bool { is_target(p) && unused_for(p).is_some_and(|s| !in_use(s, false)) }

fn target_item(path: PathBuf, bytes: u64, secs: u64) -> Item {
    let days = secs / (24 * HOUR);
    Item { risk: if secs >= IDLE { Risk::Rebuild } else { Risk::Ask }, how: How::Target, label: tf!("{} (последняя сборка: {} дн. назад)", "{} (last build: {} days ago)", ja: "{} (最後のビルド: {} 日前)", pt: "{} (última compilação: há {} dias)", zh: "{}（上次构建：{} 天前）", es: "{} (última compilación: hace {} días)", de: "{} (letzter Build: vor {} Tagen)", fr: "{} (dernière compilation : il y a {} jours)", tr: "{} (son derleme: {} gün önce)", tw: "{}（上次建置：{} 天前）", uk: "{} (остання збірка: {} дн. тому)", path.display(), days),
        note: t!("Результаты сборки. Следующая сборка будет полной.", "Build output. The next build starts from scratch.", ja: "ビルドの成果物です。次回は最初からビルドされます。", pt: "Resultado da compilação. A próxima compilação começa do zero.", zh: "构建产物。下次将从头构建。", es: "Resultado de la compilación. La próxima compilación empieza de cero.", de: "Build-Ausgabe. Der nächste Build beginnt von vorn.", fr: "Résultat de compilation. La prochaine compilation repartira de zéro.", tr: "Derleme çıktısı. Sonraki derleme sıfırdan başlar.", tw: "建置產物。下次會從頭建置。", uk: "Результати збірки. Наступна збірка буде повною."), paths: vec![path], bytes, min_age: Duration::ZERO }
}

/// The items, and what was left out because it is in use.
pub(super) fn items(recs: &HashMap<u32, Rec>, tot: &HashMap<u32, u64>, drive: char) -> (Vec<Item>, Vec<String>) {
    let cargo = winrust_common::proc::list().iter().any(|(_, n)| ["cargo.exe", "rustc.exe"].iter().any(|c| n.eq_ignore_ascii_case(c)));
    let (mut v, mut busy) = (vec![], vec![]);
    for id in target_ids(recs) {
        let p = PathBuf::from(path_of(recs, id, drive).0);
        if !is_target(&p) { continue; }
        match unused_for(&p) {
            Some(s) if !in_use(s, cargo) => v.push(target_item(p, tot.get(&id).copied().unwrap_or(0), s)),
            _ => busy.push(p.display().to_string()),
        }
    }
    let var = |k: &str| env::var_os(k).map(PathBuf::from).filter(|p| p.is_absolute());
    let home = var("USERPROFILE");
    let mut add = |label: &str, note, paths: Vec<PathBuf>| v.push(Item { risk: Risk::Rebuild, how: How::Wipe, label: label.into(), note, paths, bytes: 0, min_age: Duration::ZERO });
    if let Some(c) = var("CARGO_HOME").or_else(|| home.as_ref().map(|h| h.join(".cargo"))) {
        // a running build reads the sources from here
        if cargo { busy.push(c.display().to_string()); } else {
            add(t!("Скачанные пакеты cargo", "Packages downloaded by cargo", ja: "cargo がダウンロードしたパッケージ", pt: "Pacotes baixados pelo cargo", zh: "cargo 下载的软件包", es: "Paquetes descargados por cargo", de: "Von cargo heruntergeladene Pakete", fr: "Paquets téléchargés par cargo", tr: "cargo'nun indirdiği paketler", tw: "cargo 下載的套件", uk: "Завантажені пакети cargo"), t!("Загрузятся снова при следующей сборке, для неё понадобится интернет.", "They download again on the next build, which needs the internet.", ja: "次回のビルドで再ダウンロードされます。インターネット接続が必要です。", pt: "São baixados de novo na próxima compilação, que precisará de internet.", zh: "下次构建时会重新下载，需要联网。", es: "Se vuelven a descargar en la próxima compilación, que necesitará internet.", de: "Sie werden beim nächsten Build erneut heruntergeladen, dafür ist Internet nötig.", fr: "Ils seront téléchargés à nouveau à la prochaine compilation, qui aura besoin d’Internet.", tr: "Sonraki derlemede yeniden indirilir; bunun için internet gerekir.", tw: "下次建置時會重新下載，需要網路連線。", uk: "Завантажаться знову під час наступної збірки, для неї знадобиться інтернет."),
                ["registry/cache", "registry/src", "git/checkouts", "git/db"].map(|d| c.join(d)).into());
        }
    }
    if let Some(l) = var("LOCALAPPDATA") {
        add("sccache", t!("Кеш компилятора. Наполнится снова.", "Compiler cache. It fills up again.", ja: "コンパイラーのキャッシュです。再び蓄積されます。", pt: "Cache do compilador. Ele se enche de novo.", zh: "编译器缓存。会重新生成。", es: "Caché del compilador. Se vuelve a llenar.", de: "Compiler-Cache. Er füllt sich wieder.", fr: "Cache du compilateur. Il se remplira à nouveau.", tr: "Derleyici önbelleği. Yeniden dolar.", tw: "編譯器快取。會重新產生。", uk: "Кеш компілятора. Наповниться знову."), vec![l.join("Mozilla/sccache/cache")]);
    }
    (v, busy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_folders_are_found_by_cargos_mark_outermost_only() {
        let rec = |parent, name: &str, dir| Rec { parent, name: name.into(), dir, alloc: 0, logical: 0 };
        let recs = HashMap::from([
            (10, rec(ROOT, "tm-target", true)), (11, rec(10, ".rustc_info.json", false)),
            (12, rec(10, "tests", true)), (13, rec(12, "target", true)), (14, rec(13, ".rustc_info.json", false)), // trybuild's, inside it
            (20, rec(ROOT, "target", true)), (21, rec(20, "readme.txt", false)), // a folder that only has the name
            (30, rec(ROOT, ".rustc_info.json", false)), // never the whole drive
        ]);
        assert_eq!(target_ids(&recs), HashSet::from([10]));
    }

    #[test]
    fn a_folder_needs_both_marks_and_a_fresh_one_is_never_deleted() {
        let d = env::temp_dir().join(format!("rs-du-test-target-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("debug/deps")).unwrap();
        fs::write(d.join(".rustc_info.json"), "{}").unwrap();
        assert!(!is_target(&d));
        fs::write(d.join("CACHEDIR.TAG"), "Signature: 8a477f597d28d172789f06886806bc55\n# created by cargo.\n").unwrap();
        assert!(is_target(&d) && !still_unused(&d));
        fs::write(d.join("Cargo.toml"), "").unwrap(); // CARGO_TARGET_DIR set to the project itself
        assert!(!is_target(&d));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn running_cargo_protects_what_was_used_today() {
        assert!(in_use(10, false) && !in_use(2 * HOUR, false));
        assert!(in_use(2 * HOUR, true) && !in_use(25 * HOUR, true));
        assert!(target_item("C:/a".into(), 1, IDLE).risk == Risk::Rebuild && target_item("C:/a".into(), 1, IDLE - 1).risk == Risk::Ask);
    }
}
