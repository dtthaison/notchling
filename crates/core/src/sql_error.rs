const CODE_MARK: &str = "(sqlite ";

pub fn sql_text(e: rusqlite::Error) -> String {
    match &e {
        rusqlite::Error::SqliteFailure(failure, _) => {
            format!("{e} {CODE_MARK}{})", failure.extended_code)
        }
        _ => e.to_string(),
    }
}

pub fn io_failed(text: &str) -> bool {
    text.rsplit_once(CODE_MARK)
        .and_then(|(_, rest)| rest.strip_suffix(')'))
        .and_then(|code| code.parse::<i32>().ok())
        .is_some_and(|code| code & 0xff == rusqlite::ffi::SQLITE_IOERR)
}

pub fn once_more_on_io<T>(mut step: impl FnMut() -> Result<T, String>) -> Result<T, String> {
    match step() {
        Err(why) if io_failed(&why) => step(),
        done => done,
    }
}
