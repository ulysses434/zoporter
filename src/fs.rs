use std::collections::BTreeMap;
use std::ffi::CString;

use crate::util::{esc, host_path, metric, mtype, read_str, Ctx};

extern "C" {
    fn statvfs(path: *const std::ffi::c_char, buf: *mut u8) -> i32;
}

/// Псевдо-ФС и «шумные» типы: не заполняются как обычные диски, а в
/// docker-хостах overlay/tmpfs ещё и раздувают кардинальность.
fn is_real_fs(fs_type: &str) -> bool {
    !matches!(
        fs_type,
        "proc" | "sysfs" | "tmpfs" | "devtmpfs" | "devpts" | "cgroup" | "cgroup2" | "pstore"
            | "debugfs" | "tracefs" | "securityfs" | "bpf" | "autofs" | "mqueue" | "hugetlbfs"
            | "fusectl" | "configfs" | "ramfs" | "binfmt_misc" | "nsfs" | "efivarfs" | "selinuxfs"
            | "rpc_pipefs" | "nfsd" | "overlay" | "squashfs" | "iso9660" | "udf"
    ) && !fs_type.starts_with("fuse.")
}

/// Сколько раз точка монтирования встречается в mountinfo. Bind-mount'ы
/// docker'а дают десятки одинаковых mountpoint'ов — берём только одиночные.
/// Читаем от имени pid 1: в контейнере с --path-rootfs это mountns хоста,
/// на голом железе совпадает с /proc/self.
fn mount_counts() -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for line in read_str("/proc/1/mountinfo").unwrap_or_default().lines() {
        // поля: id parent major:minor root mountpoint options ... - fstype source super
        if let Some(mp) = line.split_whitespace().nth(4) {
            *counts.entry(mp.to_string()).or_insert(0) += 1;
        }
    }
    counts
}

/// Layout struct statvfs проверен на 64-битных целях (x86_64/aarch64: size_t=8).
/// На 32-битных (armv7) layout другой и нет живой платы для проверки — collector
/// там отдаёт filesystem_collector_enabled 0, чем врал бы смещением полей.
#[cfg(target_pointer_width = "64")]
pub fn collect(ctx: &Ctx, out: &mut String) {
    mtype(out, "zoporter_filesystem_collector_enabled", "gauge");
    metric(out, ctx, "zoporter_filesystem_collector_enabled", "", 1.0);
    let mounts = mount_counts();
    let mut buf = [0u8; 256];
    let mut rendered = String::new();

    for line in read_str("/proc/1/mounts").unwrap_or_default().lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 3 {
            continue;
        }
        let (dev, mp, fstype) = (f[0], f[1], f[2]);
        if !is_real_fs(fstype) || mounts.get(mp).copied().unwrap_or(1) > 1 {
            continue;
        }
        // Лейблы — хостовые пути, statvfs — по физическому пути внутри rootfs.
        let Ok(c) = CString::new(host_path(mp)) else { continue };
        if unsafe { statvfs(c.as_ptr(), buf.as_mut_ptr()) } != 0 {
            continue;
        }
        let rd = |off: usize| u64::from_le_bytes(buf[off..off + 8].try_into().unwrap());
        let frsize = rd(8);
        let blocks = rd(16);
        let bavail = rd(32);
        if blocks == 0 || frsize == 0 {
            continue;
        }
        let size = blocks.saturating_mul(frsize) as f64;
        let free = bavail.saturating_mul(frsize) as f64;
        let used = (size - free).max(0.0);
        let lbl = format!(
            "mountpoint=\"{}\",fstype=\"{}\",device=\"{}\"",
            esc(mp),
            esc(fstype),
            esc(dev)
        );
        metric(&mut rendered, ctx, "zoporter_filesystem_size_bytes", &lbl, size);
        metric(&mut rendered, ctx, "zoporter_filesystem_used_bytes", &lbl, used);
        metric(&mut rendered, ctx, "zoporter_filesystem_free_bytes", &lbl, free);
        metric(&mut rendered, ctx, "zoporter_filesystem_used_ratio", &lbl, used / size);
    }

    if !rendered.is_empty() {
        mtype(out, "zoporter_filesystem_size_bytes", "gauge");
        mtype(out, "zoporter_filesystem_used_bytes", "gauge");
        mtype(out, "zoporter_filesystem_free_bytes", "gauge");
        mtype(out, "zoporter_filesystem_used_ratio", "gauge");
        out.push_str(&rendered);
    }
}

/// 32-бит: layout не проверен на железе — отдаём только enabled 0, чтобы тишина
/// была объяснима.
#[cfg(not(target_pointer_width = "64"))]
pub fn collect(ctx: &Ctx, out: &mut String) {
    mtype(out, "zoporter_filesystem_collector_enabled", "gauge");
    metric(out, ctx, "zoporter_filesystem_collector_enabled", "", 0.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_vs_pseudo() {
        for t in ["ext4", "xfs", "btrfs", "zfs", "vfat", "exfat", "f2fs", "ntfs", "jfs", "nfs", "nfs4", "smb3", "cifs"] {
            assert!(is_real_fs(t), "{t}");
        }
        for t in [
            "proc", "sysfs", "tmpfs", "devtmpfs", "devpts", "cgroup", "cgroup2",
            "pstore", "debugfs", "tracefs", "securityfs", "ramfs", "nsfs",
            "efivarfs", "selinuxfs", "nfsd", "overlay", "squashfs", "iso9660",
            "udf", "fuse.sshfs", "fuse.portal", "binfmt_misc", "mqueue",
        ] {
            assert!(!is_real_fs(t), "{t}");
        }
    }
}
