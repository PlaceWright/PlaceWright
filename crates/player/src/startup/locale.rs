//! The language and country the machine is set to.

/// As the system names it, such as `de-AT` or `de_AT.UTF-8`; empty if it says none.
pub fn system() -> String {
    #[cfg(windows)]
    return asked();
    #[cfg(not(windows))]
    return of_environment();
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn asked() -> String {
    use windows_sys::Win32::Globalization::GetUserDefaultLocaleName;
    const MOST: usize = 85;
    let mut name = [0u16; MOST];
    // SAFETY: the system writes at most as many letters as it is told there is room for,
    // and gives how many it wrote, the zero at the end counted.
    let length = unsafe { GetUserDefaultLocaleName(name.as_mut_ptr(), MOST as i32) };
    let length = usize::try_from(length).unwrap_or(0).saturating_sub(1);
    String::from_utf16_lossy(name.get(..length).unwrap_or(&[]))
}

/// As the environment names it: the first of those that say it that is set.
#[cfg(not(windows))]
fn of_environment() -> String {
    let set = |name| std::env::var(name).ok().filter(|value| !value.is_empty());
    let mut names = ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter();
    names.find_map(set).unwrap_or_default()
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn the_system_names_a_locale() {
        let locale = super::system();
        assert!(locale.len() >= 2 && locale.is_ascii(), "{locale}");
    }
}
