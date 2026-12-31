//! Manual smoke test: `XDG_CONFIG_HOME=<scratch dir> cargo run -p rusonic-cli-config --example smoke`.
//! Passwords are never printed, only whether they match.

use std::error::Error;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::time::{SystemTime, UNIX_EPOCH};

use rusonic_cli_config::{
    Config, ConfigError, Server, find_password, forget_password, store_password,
};
use secrecy::{ExposeSecret, SecretString};

type Res<T = ()> = Result<T, Box<dyn Error>>;

fn random_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut h = RandomState::new().build_hasher();
    h.write_u128(nanos);
    format!(
        "{:016x}{:016x}",
        h.finish(),
        RandomState::new().build_hasher().finish()
    )
}

fn check(label: &str, ok: bool) {
    println!("{} {label}", if ok { "PASS" } else { "FAIL" });
}

fn matches(found: &Option<SecretString>, expected: &str) -> bool {
    found.as_ref().map(|s| s.expose_secret()) == Some(expected)
}

fn main() -> Res {
    let path = Config::path()?;
    println!("config path: {}", path.display());
    let env_pw = std::env::var("AIRSONIC_PASSWORD")
        .ok()
        .filter(|v| !v.is_empty());
    println!("AIRSONIC_PASSWORD set: {}", env_pw.is_some());

    // 1. save / load / permissions / no password key in the file
    let token = random_token();
    let server = Server {
        url: "http://localhost:4040".into(),
        username: "smoke".into(),
        password_command: Some(vec!["printf".into(), "%s\n".into(), token.clone()]),
    };
    let cfg = Config {
        language: None,
        browse: None,
        server: Some(server.clone()),
        playback: None,
        keys: Default::default(),
    };
    cfg.save()?;
    let loaded = Config::load()?;
    check("save/load round trip", loaded == cfg);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path)?.permissions().mode() & 0o777;
        check(&format!("file mode is 0600 (got {mode:o})"), mode == 0o600);
    }
    let text = std::fs::read_to_string(&path)?;
    let has_pw_key = text.lines().any(|l| {
        l.trim_start().starts_with("password ") || l.trim_start().starts_with("password=")
    });
    check("file has no password key", !has_pw_key);

    // 2. resolve
    check(
        "resolve_server returns a server",
        loaded.resolve_server().is_some(),
    );

    // 3. password lookup: env wins, otherwise password_command
    let found = find_password(&server)?;
    match &env_pw {
        Some(v) => check(
            "AIRSONIC_PASSWORD matches env (precedence)",
            matches(&found, v),
        ),
        None => check("password_command output matches", matches(&found, &token)),
    }
    if env_pw.is_none() {
        let failing = Server {
            password_command: Some(vec!["false".into()]),
            ..server.clone()
        };
        check(
            "failing password_command is an error",
            find_password(&failing).is_err(),
        );
    }

    // 4. keyring round trip (only without env override, so the keyring is actually consulted)
    if let Err(e) = keyring::Entry::store_status() {
        println!("SKIP keyring not available, round trip not tested: {e}");
    } else if env_pw.is_none() {
        let kr = Server {
            url: "http://localhost".into(),
            username: "smoke-test".into(),
            password_command: None,
        };
        let kr_pw = SecretString::from(random_token());
        let result = (|| -> Res<bool> {
            store_password(&kr, &kr_pw)?;
            let got = find_password(&kr)?;
            Ok(matches(&got, kr_pw.expose_secret()))
        })();
        let cleanup = forget_password(&kr);
        match result {
            Ok(ok) => check("keyring store/find round trip matches", ok),
            Err(e) => println!("FAIL keyring store/find: {e}"),
        }
        check("keyring cleanup (forget) ok", cleanup.is_ok());
        check(
            "after forget, keyring has no entry",
            find_password(&kr)?.is_none(),
        );
    }

    // 5. password key and unknown keys are rejected with a clear message
    std::fs::write(
        &path,
        "[server]\nurl = \"http://localhost\"\nusername = \"smoke\"\npassword = \"dummy\"\n",
    )?;
    match Config::load() {
        Err(e) => check(
            &format!("password key rejected: {e}"),
            matches!(e, ConfigError::PasswordInConfig),
        ),
        Ok(_) => check("password key rejected", false),
    }
    std::fs::write(&path, "[server]\nfoo = 1\n")?;
    match Config::load() {
        Err(e) => check(
            &format!("unknown key rejected: {e}"),
            e.to_string().contains("server.foo"),
        ),
        Ok(_) => check("unknown key rejected", false),
    }
    Ok(())
}
