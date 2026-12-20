//! What platform portobello is running on, for picking release downloads.

/// The OS portobello was built for: `linux`, `macos`, `windows`, ...
pub fn os() -> &'static str {
  std::env::consts::OS
}

/// The CPU architecture portobello was built for: `x86_64`, `aarch64`, ...
pub fn arch() -> &'static str {
  std::env::consts::ARCH
}

/// Whether this is a musl Linux system (e.g. Alpine).
///
/// True when portobello itself is a musl build, or when the musl loader exists,
/// which is the same check Anthropic's installer makes.
pub fn is_musl() -> bool {
  if cfg!(target_env = "musl") {
    return true;
  }
  if !cfg!(target_os = "linux") {
    return false;
  }
  ["/lib/libc.musl-x86_64.so.1", "/lib/libc.musl-aarch64.so.1"]
    .iter()
    .any(|path| std::path::Path::new(path).exists())
}

/// Whether the CPU supports AVX2. Always false off x86, where it doesn't apply.
pub fn has_avx2() -> bool {
  #[cfg(any(target_arch = "x86_64", target_arch = "x86"))]
  {
    std::arch::is_x86_feature_detected!("avx2")
  }
  #[cfg(not(any(target_arch = "x86_64", target_arch = "x86")))]
  {
    false
  }
}
