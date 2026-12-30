use epistle_server::devices::Registry;
use std::{io, path::Path};
fn main() -> io::Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let usage = "epistlectl DATA user-add NAME | users | pair NAME | devices | revoke DEVICE_ID";
    let dir = args.first().ok_or(io::Error::other(usage))?;
    let value = args.get(2).map(String::as_str).unwrap_or("");
    let result = Registry::update(Path::new(dir), |r| {
        match args.get(1).map(String::as_str) {
            Some("user-add")
                if !value.trim().eq_ignore_ascii_case("wheatley")
                    && !value.trim().is_empty()
                    && !value.chars().any(char::is_control) =>
            {
                r.users.insert(value.into());
            }
            Some("users") => {
                for name in &r.users {
                    println!("{name}")
                }
            }
            Some("devices") => {
                for (id, name) in &r.devices {
                    println!("{id} {name}")
                }
            }
            Some("pair") => return r.issue(value).map(Some),
            Some("revoke") if r.devices.remove(value).is_some() => {
                r.endpoints.remove(value);
            }
            _ => return Err(io::Error::other(usage)),
        }
        Ok(None)
    })?;
    if let Some(code) = result {
        println!("{code}")
    }
    Ok(())
}
