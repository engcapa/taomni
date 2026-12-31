//! No interactive shell or prompt forwarding. Only the explicit password
//! then TOTP profile enters this branch, after direct SSH host-key matching.
use super::*;
use russh::{
    MethodKind,
    client::{AuthResult, KeyboardInteractiveAuthResponse as Response},
};

fn continuation(auth: &AuthResult) -> bool {
    matches!(auth,AuthResult::Failure { partial_success: true, remaining_methods }
       if &remaining_methods[..] == [MethodKind::KeyboardInteractive])
}

fn recognized(reply: &Response) -> bool {
    let Response::InfoRequest {
        name,
        instructions,
        prompts,
    } = reply
    else {
        return false;
    };
    let [prompt] = prompts.as_slice() else {
        return false;
    };
    name.is_empty()
        && instructions.is_empty()
        && !prompt.echo
        && prompt.prompt == "Verification code: "
}

pub(super) async fn complete(
    session: &mut client::Handle<Host>,
    review: &Arc<Review>,
    checked: &Arc<AtomicBool>,
    auth: AuthResult,
) -> Result<()> {
    if review.access.scope != Scope::SshRevision
        || !continuation(&auth)
        || !checked.load(Ordering::Acquire)
    {
        return Err(Permissions);
    }
    current(review).await?;
    let target = &review.remote()?.source.target;
    let challenge = session
        .authenticate_keyboard_interactive_start(target.principal.clone(), None)
        .await
        .map_err(|_| Permissions)?;
    if !recognized(&challenge) || !checked.load(Ordering::Acquire) {
        return Err(Permissions);
    }
    let mut answer = super::super::authentication::respond(review.clone(), checked.clone()).await?;
    answer.recheck().await?;
    if !answer.fresh() || !checked.load(Ordering::Acquire) {
        return Err(Revoked);
    }
    // The library owns this one allocation after submission. Never log
    // the response, challenge text or driver error. No second prompt.
    let response = session
        .authenticate_keyboard_interactive_respond(vec![std::mem::take(&mut *answer.value)])
        .await
        .map_err(|_| Unconfirmed)?;
    if !matches!(response, Response::Success) || !checked.load(Ordering::Acquire) {
        return Err(Permissions);
    }
    answer.accepted().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use russh::{MethodSet, client::Prompt};

    #[test]
    fn r746_enrolled_hosts_require_partial_password_success_and_exactly_one_continuation() {
        let auth = |partial_success, methods: &[MethodKind]| AuthResult::Failure {
            remaining_methods: MethodSet::from(methods),
            partial_success,
        };
        let second = MethodKind::KeyboardInteractive;
        assert!(!continuation(&AuthResult::Success));
        assert!(!continuation(&auth(false, &[second])));
        assert!(!continuation(&auth(true, &[])));
        assert!(!continuation(&auth(true, &[MethodKind::Password])));
        assert!(!continuation(&auth(true, &[MethodKind::PublicKey, second])));
        assert!(continuation(&auth(true, &[second])));
    }

    #[test]
    fn r746_only_one_fixed_non_echo_challenge_reaches_the_credential_broker() {
        let prompt = "Verification code: ";
        let challenge =
            |name: &str, instructions: &str, body: &str, echo, n| Response::InfoRequest {
                name: name.into(),
                instructions: instructions.into(),
                prompts: (0..n)
                    .map(|_| Prompt {
                        prompt: body.into(),
                        echo,
                    })
                    .collect(),
            };
        assert!(recognized(&challenge("", "", prompt, false, 1)));
        for reply in [
            Response::Success,
            challenge("title", "", prompt, false, 1),
            challenge("", "instruction", prompt, false, 1),
            challenge("", "", "Password: ", false, 1),
            challenge("", "", prompt, true, 1),
            challenge("", "", prompt, false, 0),
            challenge("", "", prompt, false, 2),
            challenge("", "", "Verification code: \n", false, 1),
        ] {
            assert!(!recognized(&reply));
        }
    }
}
