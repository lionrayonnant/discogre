#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::read_toc;

#[cfg(any(windows, test))]
mod win_toc;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::read_toc;
