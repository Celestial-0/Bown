use super::{PublisherPolicy, PublisherReport};
use crate::native::{CheckedFile, absolute_from_current_dir};
use crate::stream::read_document;
use anyhow::{Context, ensure};
use ssh_key::{Algorithm, HashAlg, PublicKey, SshSig};
use std::io::{self, Read};
use std::path::Path;
use time::{Date, OffsetDateTime};

const NAMESPACE: &str = "bown-inventory";
const MAX_SIGNATURE: u64 = 64 * 1024;
const MAX_POLICY: u64 = 1024 * 1024;

pub(super) fn authenticate(
    inventory: &[u8],
    policy: &PublisherPolicy<'_>,
) -> anyhow::Result<PublisherReport> {
    ensure!(
        literal(policy.principal),
        "invalid expected publisher principal"
    );
    let bytes = read_checked(policy.signature, "publisher signature", MAX_SIGNATURE)?;
    let signature =
        parse_signature(&bytes).context("malformed or unsupported publisher signature")?;
    ensure!(
        signature.namespace() == NAMESPACE,
        "wrong publisher signature namespace; expected bown-inventory"
    );

    let allowed = read_policy(policy.allowed_signers, "allowed signers")?;
    let revoked = policy
        .revoked_keys
        .map(|path| read_policy(path, "revoked keys"))
        .transpose()?;
    let signer = authorize(&allowed, revoked.as_deref(), policy.principal, &signature)?;
    signer
        .verify(NAMESPACE, inventory, &signature)
        .map_err(|_| anyhow::anyhow!("publisher signature does not match the inventory"))?;
    Ok(PublisherReport {
        principal: policy.principal.to_owned(),
    })
}

fn read_checked(path: &Path, label: &str, limit: u64) -> anyhow::Result<Vec<u8>> {
    let absolute = absolute_from_current_dir(path)?;
    let file = CheckedFile::open(&absolute).map_err(|error| {
        // Native path diagnostics can include the caller's spelling of a path.
        match error.downcast::<io::Error>() {
            Ok(cause) if cause.kind() == io::ErrorKind::NotFound => {
                anyhow::Error::new(cause).context(format!("missing {label} file"))
            }
            Ok(cause) => anyhow::Error::new(cause).context(format!("cannot open {label} file")),
            Err(_) => anyhow::anyhow!("invalid {label} file; require a regular file without links"),
        }
    })?;
    read_document(file, limit, Vec::new(), Read::read_to_end)
        .with_context(|| format!("cannot read {label} file"))?
        .with_context(|| format!("{label} file exceeds {limit} bytes"))
}

fn read_policy(path: &Path, label: &str) -> anyhow::Result<String> {
    String::from_utf8(read_checked(path, label, MAX_POLICY)?)
        .map_err(|_| anyhow::anyhow!("{label} file is not valid UTF-8"))
}

fn parse_signature(bytes: &[u8]) -> Option<SshSig> {
    // PEM decoders can permit explanatory text before the opening boundary.
    if !bytes.starts_with(b"-----BEGIN SSH SIGNATURE-----") {
        return None;
    }
    let signature = SshSig::from_pem(bytes).ok()?;
    (signature.version() == 1
        && signature.reserved().is_empty()
        && matches!(signature.hash_alg(), HashAlg::Sha256 | HashAlg::Sha512)
        && signature.algorithm() == Algorithm::Ed25519
        && signature.public_key().is_ed25519())
    .then_some(signature)
}

fn literal(value: &str) -> bool {
    (1..=255).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._@+-".contains(&b))
}

fn policy_lines<'a>(
    text: &'a str,
    label: &str,
) -> anyhow::Result<impl Iterator<Item = (usize, &'a str)>> {
    ensure!(
        !text
            .lines()
            .any(|line| line.chars().any(|c| c.is_control() && c != '\t')),
        "malformed {label} policy: control character"
    );
    Ok(text.lines().enumerate().filter_map(|(index, line)| {
        let line = line.trim_matches([' ', '\t']);
        (!line.is_empty() && !line.starts_with('#')).then_some((index + 1, line))
    }))
}

fn public_key(algorithm: &str, encoded: &str) -> Option<PublicKey> {
    // Two length prefixes, the algorithm and the key total 51 bytes (68 base64 characters).
    if algorithm != "ssh-ed25519" || encoded.len() != 68 || !encoded.is_ascii() {
        return None;
    }
    PublicKey::from_openssh(&format!("ssh-ed25519 {encoded}")).ok()
}

// YYYYMMDDHHMMSSZ
fn timestamp(value: &str) -> Option<i64> {
    let digits = value.strip_suffix('Z')?;
    if digits.len() != 14 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let year = digits[..4].parse().ok()?;
    if year == 0 {
        return None;
    }
    let pair = |i| digits[i..i + 2].parse::<u8>().ok();
    let date = Date::from_calendar_date(year, pair(4)?.try_into().ok()?, pair(6)?).ok()?;
    Some(
        date.with_hms(pair(8)?, pair(10)?, pair(12)?)
            .ok()?
            .assume_utc()
            .unix_timestamp(),
    )
}

#[derive(Default)]
struct Restrictions {
    namespace_allowed: Option<bool>,
    after: Option<i64>,
    before: Option<i64>,
}

impl Restrictions {
    fn parse(mut text: &str) -> Option<Self> {
        let mut rules = Self::default();
        // Commas inside a quoted namespace list do not separate options.
        loop {
            let (name, rest) = text.split_once("=\"")?;
            let (value, rest) = rest.split_once('"')?;
            match name {
                "namespaces" if rules.namespace_allowed.is_none() => {
                    if !value.split(',').all(literal) {
                        return None;
                    }
                    rules.namespace_allowed = Some(value.split(',').any(|s| s == NAMESPACE));
                }
                "valid-after" if rules.after.is_none() => rules.after = Some(timestamp(value)?),
                "valid-before" if rules.before.is_none() => rules.before = Some(timestamp(value)?),
                _ => return None,
            }
            if rest.is_empty() {
                break;
            }
            text = rest.strip_prefix(',')?;
        }
        if let (Some(start), Some(end)) = (rules.after, rules.before)
            && start > end
        {
            return None;
        }
        Some(rules)
    }

    fn check(&self, now: i64) -> GrantStatus {
        if self.namespace_allowed == Some(false) {
            GrantStatus::WrongNamespace
        } else if self.after.is_some_and(|start| now < start) {
            GrantStatus::Future
        } else if self.before.is_some_and(|end| now > end) {
            GrantStatus::Expired
        } else {
            GrantStatus::Current
        }
    }
}

// Variant order sets diagnostic priority across matching grants.
#[derive(PartialEq, Eq, PartialOrd, Ord, Debug)]
enum GrantStatus {
    UnknownKey,
    WrongPrincipal,
    WrongNamespace,
    Future,
    Expired,
    Current,
}

fn grant(line: &str) -> Option<(&str, Restrictions, PublicKey)> {
    let mut fields = line.split_ascii_whitespace();
    let principals = fields.next()?;
    if !principals.split(',').all(literal) {
        return None;
    }
    let mut algorithm = fields.next()?;
    let restrictions = if algorithm == "ssh-ed25519" {
        Restrictions::default()
    } else {
        let rules = Restrictions::parse(algorithm)?;
        algorithm = fields.next()?;
        rules
    };
    Some((
        principals,
        restrictions,
        public_key(algorithm, fields.next()?)?,
    ))
}

fn authorize(
    allowed: &str,
    revoked: Option<&str>,
    principal: &str,
    signature: &SshSig,
) -> anyhow::Result<PublicKey> {
    let now = OffsetDateTime::now_utc().unix_timestamp();
    let mut status = GrantStatus::UnknownKey;
    for (number, line) in policy_lines(allowed, "allowed signers")? {
        let (principals, restrictions, key) = grant(line).with_context(|| {
            format!("malformed or unsupported allowed signers policy at line {number}")
        })?;
        if key.key_data() == signature.public_key() {
            status = status.max(if principals.split(',').any(|name| name == principal) {
                restrictions.check(now)
            } else {
                GrantStatus::WrongPrincipal
            });
        }
    }

    let mut is_revoked = false;
    if let Some(text) = revoked {
        for (number, line) in policy_lines(text, "revoked keys")? {
            let mut fields = line.split_ascii_whitespace();
            let key = public_key(fields.next().unwrap(), fields.next().unwrap_or_default())
                .with_context(|| {
                    format!("malformed or unsupported revoked keys policy at line {number}")
                })?;
            is_revoked |= key.key_data() == signature.public_key();
        }
    }
    ensure!(!is_revoked, "publisher key is revoked");
    match status {
        GrantStatus::UnknownKey => {
            anyhow::bail!("publisher key is not in the allowed signers policy")
        }
        GrantStatus::WrongPrincipal => {
            anyhow::bail!("publisher principal is not authorized for this key")
        }
        GrantStatus::WrongNamespace => {
            anyhow::bail!("publisher policy does not authorize this namespace")
        }
        GrantStatus::Future => anyhow::bail!("publisher authorization is not yet valid"),
        GrantStatus::Expired => anyhow::bail!("publisher authorization has expired"),
        GrantStatus::Current => Ok(signature.public_key().clone().into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_grant_endpoints_are_inclusive_to_the_second() {
        let rules =
            Restrictions::parse("valid-after=\"20240229235959Z\",valid-before=\"20240301000001Z\"")
                .unwrap();
        // Unix UTC times on either side of the leap-day midnight.
        assert_eq!(rules.check(1_709_251_198), GrantStatus::Future);
        assert_eq!(rules.check(1_709_251_199), GrantStatus::Current);
        assert_eq!(rules.check(1_709_251_201), GrantStatus::Current);
        assert_eq!(rules.check(1_709_251_202), GrantStatus::Expired);
        let one =
            Restrictions::parse("valid-after=\"19700101000000Z\",valid-before=\"19700101000000Z\"")
                .unwrap();
        assert_eq!(one.check(0), GrantStatus::Current);
    }
}
