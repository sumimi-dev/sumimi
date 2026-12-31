//! The backup to object storage.
//!
//! **The shards are the backup's payload**: the same files, in the same
//! layout, copied to the bucket. The copy carries a few attributes — the
//! range it holds, the schema version, the row count, the checksum — so the
//! other side can tell what it has **without downloading anything**.
//!
//! ## Where the credentials live
//!
//! In a file of their own, next to the instance (`backup.json`, mode 0600):
//! the secret must not be in the environment, where every process on the box
//! can read it.
//!
//! ## The rule
//!
//! **The hot rows go only after the backup is verified.** A backup that is
//! running, that failed, or whose result could not be read back — all of them
//! mean "keep the hot rows".

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result};
use object_store::aws::AmazonS3Builder;
use object_store::path::Path as ObjectPath;
use object_store::{Attribute, AttributeValue};
use object_store::{GetOptions, ObjectStore, PutPayload, PutOptions};
use serde::{Deserialize, Serialize};

/// The name of the file the credentials live in, inside the instance
/// directory.
pub const FILE: &str = "backup.json";

/// Where the backup goes, and how to get in.
///
/// **Every S3-compatible service is the same thing here**: R2, OSS, MinIO, and
/// AWS itself — the endpoint and the region are what tell them apart.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Target {
    /// The bucket the shards go into.
    pub bucket: String,
    /// The prefix inside the bucket — the instance's own space in it.
    #[serde(default)]
    pub prefix: String,
    /// The endpoint. R2's is `https://<account>.r2.cloudflarestorage.com`.
    #[serde(default)]
    pub endpoint: Option<String>,
    /// The region. R2's is `auto`.
    #[serde(default)]
    pub region: Option<String>,
    /// The access key id.
    pub access_key_id: String,
    /// The secret access key.
    pub secret_access_key: String,
}

impl Target {
    /// Read the target from the instance directory.
    ///
    /// `None` when there is no file — **the backup is off**, and the hot rows
    /// are not deleted on the strength of it.
    pub fn load(dir: &Path) -> Result<Option<Self>> {
        let path = dir.join(FILE);
        if !path.is_file() {
            return Ok(None);
        }
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let target: Target = serde_json::from_str(&text)
            .with_context(|| format!("parsing {}", path.display()))?;
        Ok(Some(target))
    }

    /// Write the target into the instance directory.
    ///
    /// The file is written with mode 0600: **the secret is in it**.
    pub fn save(&self, dir: &Path) -> Result<()> {
        let path = dir.join(FILE);
        let text = serde_json::to_string_pretty(self)?;
        std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))?;
        set_private(&path)?;
        Ok(())
    }

    /// The client.
    ///
    /// **The credentials are given explicitly** — the client must not pick
    /// them up from the environment by accident.
    pub fn store(&self) -> Result<Arc<dyn ObjectStore>> {
        let mut builder = AmazonS3Builder::new()
            .with_bucket_name(&self.bucket)
            .with_access_key_id(&self.access_key_id)
            .with_secret_access_key(&self.secret_access_key)
            // **Path style**: the S3-compatible services are reached by the
            // path, not by a host name per bucket.
            .with_virtual_hosted_style_request(false);
        if let Some(endpoint) = &self.endpoint {
            builder = builder.with_endpoint(endpoint);
        }
        if let Some(region) = &self.region {
            builder = builder.with_region(region);
        }
        let store = builder
            .build()
            .context("building the object store client")?;
        Ok(Arc::from(store))
    }

    /// The target as the cold tier's remote — the reports can read the
    /// bucket instead of the shards beside the file.
    pub fn remote(&self) -> crate::service::cold::Remote {
        crate::service::cold::Remote {
            bucket: self.bucket.clone(),
            prefix: self.prefix.clone(),
            endpoint: self.endpoint.clone(),
            region: self.region.clone(),
            access_key_id: self.access_key_id.clone(),
            secret_access_key: self.secret_access_key.clone(),
            url: None,
            keys: Vec::new(),
        }
    }

    /// The key of a shard: the prefix, the site, and the path under the
    /// site's cold directory.
    ///
    /// **The layout is the same as the local one** ⇒ ⇒ a customer who
    /// downloads the backup finds the files where they expect them, and the
    /// tools that read hive partitions can prune by the part.
    pub fn key_of(&self, site: &str, relative: &Path) -> String {
        let mut key = String::new();
        if !self.prefix.is_empty() {
            key.push_str(self.prefix.trim_matches('/'));
            key.push('/');
        }
        key.push_str(site);
        key.push('/');
        let text = relative.to_string_lossy().replace('\\', "/");
        key.push_str(text.trim_start_matches('/'));
        key
    }
}

/// What the copy of a shard says about itself.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Attributes {
    /// The first moment the shard holds (epoch seconds).
    pub epoch_start: i64,
    /// The moment after the last one it holds.
    pub epoch_end: i64,
    /// The schema version the shard was written with.
    pub schema_version: i64,
    /// The rows it holds.
    pub rows: i64,
    /// Its size in bytes.
    pub bytes: u64,
    /// The SHA-256 of the file.
    pub checksum: String,
}

impl Attributes {
    /// The attributes as the object store carries them.
    ///
    /// **They are the object's own metadata** (`x-amz-meta-…` on S3) ⇒ ⇒ the
    /// other side can read them with a HEAD, without downloading the file.
    fn to_attributes(&self) -> object_store::Attributes {
        let mut attributes = object_store::Attributes::new();
        let mut put = |name: &'static str, value: String| {
            attributes.insert(
                Attribute::Metadata(name.into()),
                AttributeValue::from(value),
            );
        };
        put("sumimi-epoch-start", self.epoch_start.to_string());
        put("sumimi-epoch-end", self.epoch_end.to_string());
        put("sumimi-schema-version", self.schema_version.to_string());
        put("sumimi-rows", self.rows.to_string());
        put("sumimi-bytes", self.bytes.to_string());
        put("sumimi-checksum", self.checksum.clone());
        attributes
    }

    /// The attributes as they come back.
    fn from_attributes(attributes: &object_store::Attributes) -> Self {
        let mut values: HashMap<String, String> = HashMap::new();
        for (key, value) in attributes.iter() {
            if let Attribute::Metadata(name) = key {
                values.insert(name.to_string(), value.as_ref().to_string());
            }
        }
        let number = |key: &str| -> i64 {
            values
                .get(key)
                .and_then(|value| value.parse().ok())
                .unwrap_or(0)
        };
        Self {
            epoch_start: number("sumimi-epoch-start"),
            epoch_end: number("sumimi-epoch-end"),
            schema_version: number("sumimi-schema-version"),
            rows: number("sumimi-rows"),
            bytes: number("sumimi-bytes") as u64,
            checksum: values
                .get("sumimi-checksum")
                .cloned()
                .unwrap_or_default(),
        }
    }
}

/// The SHA-256 of a file.
pub fn checksum(path: &Path) -> Result<String> {
    use sha2::{Digest, Sha256};
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

/// Copy one shard to the bucket.
///
/// **The copy carries the attributes** ⇒ ⇒ the other side can tell what it
/// has without downloading anything.
pub async fn upload(
    store: &Arc<dyn ObjectStore>,
    key: &str,
    file: &Path,
    attributes: &Attributes,
) -> Result<()> {
    let bytes = std::fs::read(file).with_context(|| format!("reading {}", file.display()))?;
    let path = ObjectPath::from(key);
    let options = PutOptions {
        attributes: attributes.to_attributes(),
        ..Default::default()
    };
    store
        .put_opts(&path, PutPayload::from(bytes), options)
        .await
        .with_context(|| format!("uploading {key}"))?;
    Ok(())
}

/// Write the manifest — the list of a site's shards — beside them.
///
/// **It is what an address-only reader needs** ⇒ ⇒ whoever puts the shards
/// in a bucket writes it, and the customer restores with it as well.
pub async fn write_manifest(
    store: &Arc<dyn ObjectStore>,
    key: &str,
    keys: &[String],
) -> Result<()> {
    let body = serde_json::to_vec(keys)?;
    let path = ObjectPath::from(key);
    store
        .put(&path, PutPayload::from(body))
        .await
        .with_context(|| format!("writing the manifest {key}"))?;
    Ok(())
}

/// Check that the copy is there and says what it should.
///
/// **Two things come back**: the object's own size, and the attributes it
/// carries. The size is the object's own ⇒ ⇒ it cannot be a claim we made;
/// the attributes are ours ⇒ ⇒ they are checked against the file.
pub async fn verify(
    store: &Arc<dyn ObjectStore>,
    key: &str,
    attributes: &Attributes,
) -> Result<()> {
    let path = ObjectPath::from(key);
    let result = store
        .get_opts(&path, GetOptions::default())
        .await
        .with_context(|| format!("reading back {key}"))?;
    let size = result.meta.size;
    if size != attributes.bytes {
        anyhow::bail!(
            "{key} came back with {size} bytes, the file has {}",
            attributes.bytes
        );
    }
    let back = Attributes::from_attributes(&result.attributes);
    if back.checksum != attributes.checksum {
        anyhow::bail!("{key} came back with another checksum");
    }
    Ok(())
}

/// **What a restore brought back.**
#[derive(Debug, Default, Clone, Copy)]
pub struct Restored {
    /// **How many files came back.**
    pub files: usize,
    /// **How many bytes came back.**
    pub bytes: u64,
}

/// **The key of a site's manifest** — beside its shards ⇒ ⇒.
pub fn manifest_key(target: &Target, site: &str) -> String {
    let prefix = target.prefix.trim_matches('/');
    if prefix.is_empty() {
        format!("{site}/manifest.json")
    } else {
        format!("{prefix}/{site}/manifest.json")
    }
}

/// **Restore a site's shards** — the manifest says which files are there ⇒ ⇒
/// and each one comes back into the cold tree ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The index does not come back** ⇒ ⇒ — it is derived ⇒ ⇒ — and it is
/// ⇒ ⇒ rebuilt after the restore ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
pub async fn restore_site(
    store: &Arc<dyn ObjectStore>,
    target: &Target,
    site: &str,
    cold_dir: &Path,
) -> Result<Restored> {
    let key = manifest_key(target, site);
    let path = ObjectPath::from(key.as_str());
    let result = store
        .get(&path)
        .await
        .with_context(|| format!("reading {key}"))?;
    let body = result.bytes().await.context("reading the manifest's bytes")?;
    let keys: Vec<String> =
        serde_json::from_slice(&body).with_context(|| format!("parsing {key}"))?;
    let mut restored = Restored::default();
    for relative in keys {
        let object_key = target.key_of(site, Path::new(&relative));
        let object = ObjectPath::from(object_key.as_str());
        let got = store
            .get(&object)
            .await
            .with_context(|| format!("reading {object_key}"))?;
        let bytes = got.bytes().await.context("reading the shard's bytes")?;
        let path = cold_dir.join(site).join(&relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("making {}", parent.display()))?;
        }
        std::fs::write(&path, &bytes)
            .with_context(|| format!("writing {}", path.display()))?;
        restored.files += 1;
        restored.bytes += bytes.len() as u64;
    }
    Ok(restored)
}

/// Make a file readable by its owner only.
fn set_private(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let permissions = std::fs::Permissions::from_mode(0o600);
        std::fs::set_permissions(path, permissions)
            .with_context(|| format!("making {} private", path.display()))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// The file the credentials live in, inside the instance directory.
pub fn path_in(dir: &Path) -> PathBuf {
    dir.join(FILE)
}
