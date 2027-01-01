use crate::detect::{self, Content};
use crate::i18n::tr;
use anyhow::{bail, Context, Result};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Read;
use std::os::windows::{ffi::OsStringExt, process::CommandExt};
use std::path::{Path, PathBuf};
use toml::Value;

#[derive(Clone, Copy)]
pub struct Game {
    pub title: u32,
    pub media: u32,
    pub has_update: bool,
}

pub type Reply = crossbeam_channel::Sender<Result<Game>>;

pub fn storage() -> PathBuf {
    crate::paths::saves_dir("xbox360").join("xbox360")
}

pub fn request(helper: &Path, game: &Path, update: Option<&Path>) -> Result<Game> {
    let path = match detect::detect(game)?.content {
        Content::File(path) => path,
        Content::Archived { .. } => {
            bail!("{}", tr("Extraia primeiro o jogo do arquivo compactado."))
        }
    };
    let mut child = std::process::Command::new(helper);
    child.creation_flags(0x08000000);
    child.arg(if update.is_some() {
        "--lr_manage=install-tu"
    } else {
        "--lr_manage=inspect"
    });
    child.arg(argument("--target=", &path));
    child.arg(argument("--storage_root=", &storage()));
    if let Some(path) = update {
        child.arg(argument("--lr_package=", path));
    }
    let output = child
        .output()
        .context(tr("Não foi possível iniciar o utilitário do Xbox 360."))?;
    let out = String::from_utf8_lossy(&output.stdout);
    let reply = out
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix("FLIPERAMA_X360 "))
        .context(tr("O utilitário do Xbox 360 não respondeu."))?;
    if let Some(error) = reply.strip_prefix("ERROR ") {
        bail!(
            "{}",
            tr(match error {
                "invalid-game" => "Não foi possível identificar a versão do jogo.",
                "invalid-package" => "O pacote de atualização está inválido ou incompleto.",
                "not-title-update" => "Escolha um pacote de atualização (TU) do Xbox 360.",
                "wrong-title" => "Esta atualização pertence a outro jogo.",
                "wrong-media" => "Esta atualização pertence a outra edição do jogo.",
                _ => "Não foi possível gravar a atualização.",
            })
        );
    }
    let values: Vec<_> = reply.split_ascii_whitespace().collect();
    match values.as_slice() {
        ["OK", title, media, _, installed] => Ok(Game {
            title: u32::from_str_radix(title, 16)?,
            media: u32::from_str_radix(media, 16)?,
            has_update: *installed == "1",
        }),
        _ => bail!("{}", tr("Resposta inválida do utilitário do Xbox 360.")),
    }
}

fn argument(prefix: &str, path: &Path) -> OsString {
    let mut arg = OsString::from(prefix);
    arg.push(path.as_os_str());
    arg
}

pub fn helper(core: &Path) -> Result<PathBuf> {
    let lib = unsafe { libloading::Library::new(core) }?;
    let extract = unsafe {
        lib.get::<unsafe extern "C" fn(*mut u16, usize) -> bool>(b"fliperama_xbox360_helper_path\0")
    }
    .context(tr("Atualize o núcleo do Xbox 360."))?;
    let mut path = [0u16; 2048];
    if !unsafe { extract(path.as_mut_ptr(), path.len()) } {
        bail!(
            "{}",
            tr("Não foi possível iniciar o utilitário do Xbox 360.")
        );
    }
    let len = path
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(path.len());
    Ok(PathBuf::from(OsString::from_wide(&path[..len])))
}

pub fn patch_name(name: &OsStr) -> bool {
    name.to_string_lossy()
        .to_ascii_lowercase()
        .ends_with(".patch.toml")
}

pub struct PatchFile {
    pub path: PathBuf,
    title: u32,
    body: Value,
}

impl PatchFile {
    fn read(path: &Path) -> Result<Self> {
        let mut text = String::new();
        fs::File::open(path)?
            .take(1024 * 1024 + 1)
            .read_to_string(&mut text)?;
        let invalid = || tr("O arquivo .patch.toml está inválido ou incompleto.");
        if !path.file_name().is_some_and(patch_name) || text.len() > 1024 * 1024 {
            bail!("{}", invalid());
        }
        let body: Value = toml::from_str(text.trim_start_matches('\u{feff}')).context(invalid())?;
        let title_id = body
            .get("title_id")
            .and_then(Value::as_str)
            .context(invalid())?;
        let title = u32::from_str_radix(title_id, 16).context(invalid())?;
        let is_hash = |text: &str| !text.is_empty() && u64::from_str_radix(text, 16).is_ok();
        let valid_hash = match body.get("hash") {
            Some(Value::String(text)) => is_hash(text),
            Some(Value::Array(list)) => {
                !list.is_empty() && list.iter().all(|hash| hash.as_str().is_some_and(is_hash))
            }
            _ => false,
        };
        if !valid_hash
            || body.get("title_name").and_then(Value::as_str).is_none()
            || !body
                .get("patch")
                .and_then(Value::as_array)
                .is_some_and(|items| !items.is_empty() && items.iter().all(Value::is_table))
        {
            bail!("{}", invalid());
        }
        Ok(Self {
            path: path.to_owned(),
            title,
            body,
        })
    }

    pub fn import(path: &Path, title: u32) -> Result<()> {
        let mut patch = Self::read(path)?;
        if title != patch.title {
            bail!("{}", tr("Este patch pertence a outro jogo."));
        }
        let mut identity = patch.body.clone();
        let groups = identity
            .get_mut("patch")
            .and_then(Value::as_array_mut)
            .unwrap();
        for group in groups {
            group
                .as_table_mut()
                .unwrap()
                .insert("is_enabled".into(), Value::Boolean(false));
        }
        let fingerprint = crc32fast::hash(toml::to_string(&identity)?.as_bytes());
        patch.path = storage().join("patches").join(format!(
            "{title:08X} - Fliperama {fingerprint:08X}.patch.toml"
        ));
        if !patch.path.is_file() {
            patch.save()?;
        }
        Ok(())
    }

    pub fn list_for(title: u32, game: &Path) -> Vec<Self> {
        let mut dirs = vec![storage().join("patches")];
        if let Some(parent) = game.parent() {
            dirs.push(parent.to_owned());
            dirs.push(parent.join("patches"));
        }
        Self::from_dirs(title, &dirs)
    }

    fn from_dirs(title: u32, dirs: &[PathBuf]) -> Vec<Self> {
        let mut files = std::collections::BTreeMap::new();
        for dir in dirs {
            for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
                let name = entry.file_name();
                if !patch_name(&name)
                    || !name
                        .to_string_lossy()
                        .get(..8)
                        .is_some_and(|id| u32::from_str_radix(id, 16).is_ok())
                {
                    continue;
                }
                if let Ok(patch) = Self::read(&entry.path()) {
                    if patch.title == title {
                        files.insert(name.to_string_lossy().to_ascii_lowercase(), patch);
                    }
                }
            }
        }
        files.into_values().collect()
    }

    pub fn groups(&self) -> impl Iterator<Item = (&str, &str, bool)> {
        self.body
            .get("patch")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|group| {
                let name = group
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_else(|| tr("Patch sem nome"));
                let desc = group.get("desc").and_then(Value::as_str).unwrap_or("");
                let on = group
                    .get("is_enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                (name, desc, on)
            })
    }

    pub fn set(&mut self, index: usize, enabled: bool) -> Result<()> {
        let group = &mut self.body["patch"].as_array_mut().unwrap()[index];
        let previous = group
            .as_table_mut()
            .unwrap()
            .insert("is_enabled".into(), Value::Boolean(enabled));
        if let Err(error) = self.save() {
            let group = self.body["patch"].as_array_mut().unwrap()[index]
                .as_table_mut()
                .unwrap();
            if let Some(previous) = previous {
                group.insert("is_enabled".into(), previous);
            } else {
                group.remove("is_enabled");
            }
            return Err(error);
        }
        Ok(())
    }

    fn save(&self) -> Result<()> {
        write_atomic(&self.path, toml::to_string_pretty(&self.body)?.as_bytes())
    }
}

pub fn valid_profile(name: &str) -> bool {
    let name = name.trim_end();
    name.len() <= 15
        && name.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b' ')
        && !name.contains("  ")
}

pub(crate) fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    let file = path.with_extension("tmp");
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(&file, data)?;
    if let Err(error) = fs::rename(&file, path) {
        let _ = fs::remove_file(&file);
        return Err(error.into());
    }
    Ok(())
}

#[test]
fn sidecars_prefer_local_patches_and_check_title() {
    let root = std::env::temp_dir().join(format!("edge-patches-{}", std::process::id()));
    let dirs = [root.join("global"), root.join("patches")];
    for dir in &dirs {
        fs::create_dir_all(dir).unwrap();
        for id in ["12345678", "ABCD1234"] {
            fs::write(
                dir.join(format!("{id}.patch.toml")),
                format!(
                    r#"
title_id = "{id}"
title_name = "Test"
hash = "01"
[[patch]]
name = "Test"
is_enabled = true
"#
                ),
            )
            .unwrap();
        }
    }
    let patches = PatchFile::from_dirs(0x12345678, &dirs);
    assert_eq!(patches.len(), 1);
    assert_eq!(patches[0].path, dirs[1].join("12345678.patch.toml"));
    assert!(patches[0].groups().next().unwrap().2);
    fs::remove_dir_all(root).unwrap();
}
