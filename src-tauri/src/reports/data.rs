//! `大纲.md` 头里的「数据」能指到哪、怎么读。
//!
//! Studio 里写 Studio 相对路径；Studio 外只认 Pith 登记过的项目文件夹（含挂的文件夹），写完整路径或 `~/…`。
//! 都走到真身再判断，不进任何 `.pith/`，过 `project::roots` 的规矩，只收实际文件。云端来的调用只认 Studio 里的。

use std::fs::OpenOptions;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};

use crate::project::roots::{self, Fence};
use crate::project::store;
use crate::pith_tools::Origin;
use crate::{AppState, Studio};

/// 数据文件最大多少
const MAX: u64 = 4 * 1024 * 1024;

/// 这次调用读得到哪些数据。库里的东西在建它时一次取完，排版拿着报告锁时不再碰库
pub(crate) struct DataScope {
    fence: Fence,
    /// 登记过的项目文件夹（真身）
    folders: Vec<PathBuf>,
    cloud: bool,
}

impl DataScope {
    /// 在拿报告锁之前调
    pub(crate) fn load(state: &AppState, origin: Origin) -> Result<Self, String> {
        let cloud = origin == Origin::Cloud;
        state.with_db(|c| {
            let mut folders = Vec::new();
            if !cloud {
                for project in store::list(c)? {
                    folders.push(project.root);
                    folders.extend(project.folders.into_iter().map(|f| f.path));
                }
            }
            Ok(Self::new(crate::project::fence(c, &state.paths.root), folders, cloud))
        })
    }

    pub(super) fn new(fence: Fence, folders: Vec<String>, cloud: bool) -> Self {
        // 登记时存的就是真身；现在走出来不是它自己，说明那个位置换成了链接，不再算登记过的
        let folders = folders.into_iter().map(PathBuf::from)
            .filter(|path| path.canonicalize().is_ok_and(|real| real == *path)).collect();
        Self { fence, folders, cloud }
    }

    #[cfg(test)]
    pub(super) fn studio_only(studio: &Studio) -> Self {
        Self::new(Fence::new(&crate::project::home(), &studio.root, &studio.root), Vec::new(), false)
    }

    /// 读「数据」指的那份
    pub(super) fn read(&self, studio: &Studio, raw: &str) -> Result<Vec<u8>, String> {
        let path = if raw.starts_with(['/', '~']) { self.outside(raw)? } else { self.inside(studio, raw)? };
        let missing = || format!("找不到数据文件「{raw}」。");
        // 真身里没有链接了：再打开时变成链接的不跟；命名管道不等
        let mut file = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(&path).map_err(|_| missing())?;
        let meta = file.metadata().map_err(|_| missing())?;
        if !meta.is_file() {
            return Err(format!("「数据」要指到一个文件：{raw}。"));
        }
        let mut bytes = Vec::new();
        file.by_ref().take(MAX + 1).read_to_end(&mut bytes).map_err(|_| format!("读不了数据文件「{raw}」。"))?;
        if bytes.len() as u64 > MAX {
            return Err(format!("数据文件太大（最多 {} MB）。", MAX / 1024 / 1024));
        }
        Ok(bytes)
    }

    fn inside(&self, studio: &Studio, raw: &str) -> Result<PathBuf, String> {
        let rel = Path::new(raw);
        if raw.contains(['\\', '\0']) || !rel.components().all(|c| matches!(c, Component::Normal(_))) {
            return Err("「数据」写 Studio 相对路径，不用 . 或 ..。".into());
        }
        let root = studio.root.canonicalize().map_err(|_| "读不了 Studio。")?;
        let real = root.join(rel).canonicalize().map_err(|_| format!("找不到数据文件「{raw}」。"))?;
        let refused = || format!("「数据」不能指到这里：{raw}。");
        if !roots::inside(&root, &real) || private(&root, &real) {
            return Err(refused());
        }
        // 开发版的 Studio 在它自己的数据目录下，那一条不算
        if self.fence.off_limits.iter().any(|(_, no)| !roots::inside(no, &root) && roots::inside(no, &real)) {
            return Err(refused());
        }
        Ok(real)
    }

    fn outside(&self, raw: &str) -> Result<PathBuf, String> {
        if self.cloud {
            return Err("云端只读 Studio 里的数据，「数据」写 Studio 相对路径。".into());
        }
        let real = roots::normalize(raw, &self.fence.home).map_err(|e| format!("「数据」的路径不对：{e}"))?;
        if let Ok(rel) = real.strip_prefix(&self.fence.studio) {
            return Err(format!("这份数据在 Studio 里，「数据」写成 {}。", rel.display()));
        }
        let Some(folder) = self.folders.iter().find(|folder| roots::inside(folder, &real)) else {
            return Err(format!("「{raw}」不在 Pith 的项目文件夹里：先把那个文件夹加成项目，或把数据放进 Studio。"));
        };
        if private(folder, &real) || self.fence.check_file(&real).is_err() {
            return Err(format!("「数据」不能指到这里：{raw}。"));
        }
        Ok(real)
    }
}

/// `base` 下面某一层是 `.pith/`
fn private(base: &Path, path: &Path) -> bool {
    path.strip_prefix(base).is_ok_and(|rel| rel.iter().any(|part| part.eq_ignore_ascii_case(".pith")))
}
