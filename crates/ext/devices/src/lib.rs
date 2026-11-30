//! Pairing, listing and revoking devices.
//!
//! What a paired device is — its key, its admission, the channels it holds — is the kernel's;
//! this is the interface for managing who is paired: the methods the settings page's device list
//! calls, through what `devices.manage` hands an extension.

use harnix_ext::{caps, Access, Extension, Manifest, Registrar, Rpc, RpcError};
use serde_json::{json, Value};

/// The longest label a pairing code may carry, in characters.
pub const MAX_LABEL: usize = 64;

#[derive(Default)]
pub struct Devices;

#[async_trait::async_trait]
impl Extension for Devices {
    type Config = ();

    fn manifest(&self) -> Manifest {
        Manifest::new("devices", env!("CARGO_PKG_VERSION"))
            .title("Devices")
            .disclosure("配对、列出、吊销设备；吊销时断开它的所有通道")
            .requires([caps::DEVICES_MANAGE])
    }

    fn register(&self, r: &mut Registrar<'_, ()>) {
        r.method("list")
            .access(Access::device())
            .describe("the paired devices")
            .raw(|call, _| async move { Ok(call.ext().devices()?.list()) });
        r.method("pair.begin")
            .access(Access::device())
            .consequential()
            .describe("a pairing code for a new device, shown once: {label?} (at most 64 characters)")
            .raw(|call, params| async move {
                let label = label_of(&params)?;
                Ok(call.ext().devices()?.pair_begin(&label))
            });
        r.method("pair.complete")
            .access(Access::device())
            .consequential()
            .describe("finish pairing with the code and the device's public key")
            .raw(|call, params| async move {
                call.ext().devices()?.pair_complete(&require(&params, "code")?, &require(&params, "public_key")?)
            });
        r.method("revoke")
            .access(Access::device())
            .consequential()
            .describe("forget a device and end every channel it holds")
            .raw(|call, params| async move {
                let revoked = call.ext().devices()?.revoke(&require(&params, "device_id")?);
                Ok(json!({"revoked": revoked}))
            });
    }
}

/// The label given, trimmed and at most [`MAX_LABEL`] characters; `device` when none.
fn label_of(params: &Value) -> Rpc<String> {
    let label = params.get("label").and_then(Value::as_str).map(str::trim).filter(|l| !l.is_empty()).unwrap_or("device");
    if label.chars().count() > MAX_LABEL {
        return Err(RpcError::invalid_params(format!("`label` is at most {MAX_LABEL} characters")));
    }
    Ok(label.to_string())
}

fn require(params: &Value, key: &str) -> Rpc<String> {
    params
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| RpcError::invalid_params(format!("missing {key}")))
}

#[cfg(test)]
mod tests {
    use harnix_ext::{ErasedExtension, ExtId};
    use serde_json::json;

    use super::*;

    #[test]
    fn issuing_a_pairing_code_is_kept_in_the_timeline_like_finishing_one() {
        let d = ErasedExtension::register(&Devices, &ExtId::native("devices").unwrap(), &Value::Null).unwrap();
        for m in d.methods() {
            let expected = m.name() != "devices.list";
            assert_eq!(m.access().is_consequential(), expected, "{}", m.name());
        }
        assert_eq!(d.methods().len(), 4);
    }

    #[test]
    fn a_label_is_trimmed_defaulted_and_bounded() {
        assert_eq!(label_of(&json!({})).unwrap(), "device");
        assert_eq!(label_of(&json!({"label": "  "})).unwrap(), "device");
        assert_eq!(label_of(&json!({"label": " phone "})).unwrap(), "phone");
        assert!(label_of(&json!({"label": "x".repeat(MAX_LABEL)})).is_ok());
        assert!(label_of(&json!({"label": "x".repeat(MAX_LABEL + 1)})).is_err());
    }
}
