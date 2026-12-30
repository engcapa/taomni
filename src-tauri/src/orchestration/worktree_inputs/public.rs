//! Common public-sample policy for checkout input and recovery.
//! Callers must enforce ownership, selection and their own transport.
use crate::orchestration::{
    executor::EphemeralSecretFilter,
    picker_input,
    search_projection::{restricted, sensitive_name},
};

pub(in crate::orchestration) const LIMIT: usize = 8192;

pub(in crate::orchestration) fn candidate(name: &str) -> bool {
    if name.len() > 80 || !picker_input::normal(name) || sensitive_name(name) {
        return false;
    }
    let Some(stem) = [".sample", ".example", ".public.txt"]
        .iter()
        .find_map(|ext| name.strip_suffix(ext))
    else {
        return false;
    };
    if stem.is_empty()
        || !stem.as_bytes()[0].is_ascii_alphanumeric()
        || !stem
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return false;
    }
    let folded = stem.to_ascii_lowercase().replace(['-', '_'], "");
    ![
        "env",
        "password",
        "passwd",
        "account",
        "profile",
        "credential",
        "key",
        "secret",
        "cookie",
        "access",
        "token",
        "auth",
        "private",
        "rsa",
        "ssh",
        "kube",
        "certificate",
        "vault",
        "idp",
        "wallet",
        "netrc",
        "login",
        "session",
        "bearer",
        "config",
        "settings",
        "proxy",
        "webhook",
    ]
    .iter()
    .any(|term| folded.contains(term))
        && !restricted(name, &EphemeralSecretFilter::new(0, vec![]))
}

pub(in crate::orchestration) fn public(data: &str, epoch: u64) -> bool {
    if data.trim().is_empty() || data.len()>LIMIT || data.replace("\r\n","\n").contains('\r')
        || data.chars().any(|c|matches!(c,'\u{061c}'|'\u{00ad}'|'\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'\u{feff}'))
        || restricted(data,&EphemeralSecretFilter::new(epoch,vec![])) {
        return false;
    }
    let lower = data.to_lowercase();
    ![
        "-----begin",
        "password",
        "secret",
        "passwd",
        "token",
        "cookie",
        "credential",
        "bearer ",
        "sessionid",
        "api_key",
        "apikey",
        "api-key",
        "private_key",
        "ssh-",
        "vault:",
        "authorization",
        "://",
        "@",
    ]
    .iter()
    .any(|term| lower.contains(term))
}
