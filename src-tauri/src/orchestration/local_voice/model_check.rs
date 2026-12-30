//! A read-only, time-stamped model diagnostic, never a file or inference
//! grant. The signed module isn't started. Selection and use of any audio
//! still independently pin the current weights.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Issue {
    Access,
    Mismatch,
    Changed,
}

fn report(
    context: &str,
    model: &ModelSelection,
    status: std::result::Result<(), Issue>,
    now: i64,
) -> Result<Value> {
    let outcome = match status {
        Ok(()) => "verified",
        Err(Issue::Access) => "access",
        Err(Issue::Mismatch) => "mismatch",
        Err(Issue::Changed) => return Err(denied()),
    };
    if !uuid(context) || !input::model_id(&model.model_id) || now <= 0 {
        return Err(denied());
    }
    let def = taomni_asr_models::model(&model.model_id).map_err(|_| denied())?;
    Ok(json!({
        "context": context, "status": outcome, "checkedAtMs": now,
        "moduleVersion": agent_voice::VERSION, "model": def.id,
        "language": model.language, "expectedBytes": def.bytes, "expectedSha256": def.sha256,
    }))
}

impl Job {
    pub(super) fn inspect_model(&self) -> Result<Value> {
        let t = &self.ticket;
        self.live()?;
        let registry = self.registry()?;
        let record = registry.get(SLUG).ok_or_else(denied)?;
        let plugin = agent_voice::Reader::bind(&registry, &record).map_err(|_| denied())?;
        let status = input::inspect_model(self.profile()?, &t.selection, &|| t.live());
        self.live()?;
        plugin.reverify(&self.registry()?).map_err(|_| denied())?;
        self.publish_for(&plugin, || {
            if t.phase.load(Ordering::Acquire) != CHOOSING || t.selected.get().is_some() {
                return Err(denied());
            }
            report(&t.context, &t.selection, status, now_ms())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r706_only_the_current_signed_model_may_be_requested_without_a_path_or_utterance() {
        let command = json!({"type":"inspectModel","confirmed":true});
        let request = |c| {
            serde_json::from_value::<Request>(
                json!({"generation":"g","subscriptionId":"s","context":Uuid::new_v4().to_string(),"command":c}),
            )
        };
        assert!(matches!(
            request(command.clone()).unwrap().command,
            Command::InspectModel { confirmed: true }
        ));
        assert!(request(json!({"type":"inspectModel"})).is_err());
        for extra in [
            "path", "text", "review", "samples", "digest", "download", "language", "model",
            "owner", "url", "secret",
        ] {
            let mut choice = command.clone();
            choice[extra] = json!(true);
            assert!(request(choice).is_err(), "unexpected parameter {extra}");
        }
    }

    #[test]
    fn r706_a_readiness_observation_cannot_supply_transcription_authority_or_the_profile_name() {
        let context = Uuid::new_v4().to_string();
        let mut model = ModelSelection {
            model_id: "whisper-base".into(),
            language: "auto".into(),
            models_root: std::env::temp_dir().join("private-model-path"),
        };
        for (name, bytes) in [("whisper-base", 147951465), ("whisper-base-q8", 81768585)] {
            model.model_id = name.into();
            for (outcome, state) in [
                (Ok(()), "verified"),
                (Err(Issue::Access), "access"),
                (Err(Issue::Mismatch), "mismatch"),
            ] {
                let r = report(&context, &model, outcome, 123).unwrap();
                assert_eq!(r["status"], state);
                assert_eq!(r["model"], name);
                assert_eq!(r["expectedBytes"], bytes);
                assert_eq!(
                    r["expectedSha256"],
                    taomni_asr_models::model(name).unwrap().sha256
                );
                assert_eq!(r["context"], context);
                assert_eq!(r.as_object().unwrap().len(), 8);
                assert!(r.get("review").is_none());
                assert!(r.get("ready").is_none());
                assert!(!r.to_string().contains("private-model-path"));
            }
            assert!(report(&context, &model, Err(Issue::Changed), 123).is_err());
            assert!(report("unknown", &model, Ok(()), 123).is_err());
        }
        model.model_id = "whisper-small".into();
        assert!(report(&context, &model, Ok(()), 123).is_err());
    }
}
