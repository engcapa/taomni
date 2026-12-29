//! A text-browser link is an approval for an exact ordered pair. A
//! successful source parse is required before constructing the second GET.
use super::*;

#[derive(Serialize, PartialEq)]
pub(super) struct Link {
    pub(super) page: Page,
    pub(super) relation: &'static str,
}

impl Link {
    pub(super) fn capture(from: &str, target: &Page) -> Result<Self> {
        let catalog = pages()?;
        let pos = |id: &str| catalog.iter().position(|p| p.id == id).ok_or_else(denied);
        let a = pos(from)?;
        let b = pos(&target.id)?;
        let relation = if a + 1 == b {
            "next"
        } else if b + 1 == a {
            "prev"
        } else {
            return Err(denied());
        };
        Ok(Self {
            page: select(from)?,
            relation,
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Proof {
    version: String,
    review: String,
    page_id: String,
    target_page_id: String,
    relation: String,
    pub(super) bytes: usize,
    pub(super) sha256: String,
}

impl Proof {
    pub(super) fn verify(&self, link: &Link, page: &Page, token: &str) -> Result<()> {
        if self.version != VERSION
            || self.review != token
            || self.page_id != link.page.id
            || self.target_page_id != page.id
            || self.relation != link.relation
            || !(1..=MAX).contains(&self.bytes)
            || self.sha256.len() != 64
            || self.sha256.bytes().all(|b| b == b'0')
            || !self
                .sha256
                .bytes()
                .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
        {
            return Err(denied());
        }
        Ok(())
    }
    fn parse(
        link: &Link,
        page: &Page,
        review: &str,
        digest: &str,
        n: usize,
        body: &[u8],
    ) -> Result<Self> {
        if body.len() > 1024 {
            return Err(denied());
        }
        let proof: Self = serde_json::from_slice(body).map_err(|_| denied())?;
        proof.verify(link, page, review)?;
        if proof.bytes != n || proof.sha256 != digest {
            return Err(denied());
        }
        Ok(proof)
    }
}

impl Input {
    pub(super) fn destination(&self, token: &str, proof: Option<&Proof>) -> Result<&Page> {
        match (&self.link, proof) {
            (None, None) => Ok(&self.page),
            (Some(link), None) => Ok(&link.page),
            (Some(link), Some(proof)) => {
                proof.verify(link, &self.page, token)?;
                Ok(&self.page)
            }
            (None, Some(_)) => Err(denied()),
        }
    }
}

pub(super) async fn activate(
    review: &Review,
    stop: CancellationToken,
    html: &[u8],
) -> std::result::Result<Proof, Failure> {
    let data = input(review)?;
    let link = data.link.as_ref().ok_or(Failure::Revoked)?;
    if !(1..=MAX).contains(&html.len()) {
        return Err(Failure::Failed);
    }
    let digest = hex::encode(Sha256::digest(html));
    let frame = json!({"version":VERSION,"review":review.token,"pageId":link.page.id,"targetPageId":data.page.id,
        "bytes":html.len(),"sha256":digest});
    let mut request = Zeroizing::new(serde_json::to_vec(&frame).map_err(|_| Failure::Failed)?);
    if request.len() >= 512 {
        return Err(Failure::Failed);
    }
    request.push(b'\n');
    request.extend_from_slice(html);
    let out = companion::exchange(review, stop, request).await?;
    Proof::parse(link, &data.page, &review.token, &digest, html.len(), &out)
        .map_err(|_| Failure::Failed)
}

#[cfg(test)]
pub(in crate::orchestration::worker_sessions) fn projection(review: &str) -> Projection {
    let Projection::Web(mut snapshot) = super::tests::projection(review) else {
        unreachable!()
    };
    snapshot.proof = Some(Proof {
        version: VERSION.into(),
        review: review.into(),
        page_id: "rust-borrowing".into(),
        target_page_id: "rust-slices".into(),
        relation: "next".into(),
        bytes: 32,
        sha256: "b".repeat(64),
    });
    Projection::Web(snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn r386_links_are_single_hop_directional_and_cannot_skip_a_chapter() {
        let origin = "rust-ownership";
        let middle = "rust-borrowing";
        let last = select("rust-slices").unwrap();
        assert!(Link::capture(origin, &last).is_err());
        assert!(Link::capture(&last.id, &last).is_err());
        assert!(Link::capture("https://doc.rust-lang.org", &last).is_err());
        assert_eq!(Link::capture(middle, &last).unwrap().relation, "next");
        assert_eq!(
            Link::capture(middle, &select(origin).unwrap())
                .unwrap()
                .relation,
            "prev"
        );
    }

    #[test]
    fn r386_before_following_a_link_verify_the_actual_source_bytes_destination_direction_and_review()
     {
        let target = select("rust-slices").unwrap();
        let link = Link::capture("rust-borrowing", &target).unwrap();
        let sha = "a".repeat(64);
        let frame = json!({"version":VERSION,"review":"token","pageId":"rust-borrowing",
            "targetPageId":"rust-slices","sha256":sha,"relation":"next","bytes":123});
        let parse = |b: &Value| {
            Proof::parse(
                &link,
                &target,
                "token",
                &sha,
                123,
                &serde_json::to_vec(b).unwrap(),
            )
        };
        assert!(parse(&frame).is_ok());
        for (key, value) in [
            ("version", json!("old")),
            ("review", json!("stale")),
            ("bytes", json!(124)),
            ("sha256", json!("c".repeat(64))),
            ("pageId", json!("rust-ownership")),
            ("targetPageId", json!("rust-borrowing")),
            ("relation", json!("prev")),
            ("targetUrl", json!("https://unrelated.invalid")),
        ] {
            let mut bad = frame.clone();
            bad[key] = value;
            assert!(parse(&bad).is_err(), "{key}");
        }
    }
}
