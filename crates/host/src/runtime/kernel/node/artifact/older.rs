//! What stands at a link of a files program from before it says which blobs hold it, as a network that has not taken a
//! newer one runs it: its `stat` says whether a file is there and which, its `read` gives the bytes.
use super::contents::{Held, misanswered};
use super::*;
use borsh_json::Interface;
use serde_json::{Value, json};

const A_READ: u64 = 1 << 20;

pub(super) fn is_given_by(interface: &Interface) -> bool {
    let asked = [stat("/"), read("/", 0, 0)];
    (asked.iter()).all(|query| interface.encode_query(query).is_ok())
}

fn stat(path: &str) -> Value {
    json!({ "stat": { "path": path, "at": null } })
}

fn read(path: &str, offset: u64, len: u64) -> Value {
    json!({ "read": { "path": path, "at": null, "offset": offset, "len": len } })
}

pub(super) async fn held<Asking>(
    ask: &impl Fn(Value) -> Asking,
    program: &str,
    path: &[String],
    offset: u64,
    len: u64,
) -> Result<Option<Held>, Read>
where
    Asking: std::future::Future<Output = Result<Value, Read>>,
{
    let path = spelled(path);
    let stood = ask(stat(&path)).await?;
    let Some(file) = stood.pointer("/stat/entry/node/file") else {
        return Ok(None);
    };
    let size = file.get("size").and_then(Value::as_u64);
    let Some((id, size)) = file.get("file").zip(size) else {
        return Err(misanswered(program));
    };
    let end = offset.saturating_add(len).min(size);
    let mut bytes = Vec::new();
    let mut at = offset;
    while at < end {
        let answered = ask(read(&path, at, (end - at).min(A_READ))).await?;
        let part = answered.pointer("/contents/bytes").and_then(Value::as_str);
        let part = part.and_then(abi::unhex).filter(|part| !part.is_empty());
        let part = part.ok_or_else(|| misanswered(program))?;
        at += part.len() as u64;
        bytes.extend(part);
    }
    Ok(Some(Held {
        version: id.to_string().into_bytes(),
        size,
        bytes,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DACHSHUND_FILES: &[u8] = include_bytes!("dachshund-files-c97a3069.schema");

    #[tokio::test]
    async fn a_files_program_from_before_is_asked_what_stands_there_then_for_its_bytes() {
        let interface = Interface::read(DACHSHUND_FILES).expect("its interface reads");
        assert!(is_given_by(&interface));
        let long = A_READ + 3;
        let ask = |query: Value| {
            assert!(interface.encode_query(&query).is_ok(), "{query}");
            let answered = match query.get("read") {
                None if query["stat"]["path"] == "/shared/plan.html" => json!({ "stat": {
                    "snapshot": null,
                    "entry": { "node": { "file": { "file": { "sha256": "07" }, "size": long } } },
                } }),
                None => json!({ "stat": { "snapshot": null, "entry": null } }),
                Some(read) => {
                    let (from, len) = (read["offset"].as_u64(), read["len"].as_u64());
                    let byte = if from == Some(0) { "01" } else { "02" };
                    json!({ "contents": { "bytes": byte.repeat(len.unwrap() as usize) } })
                }
            };
            std::future::ready(Ok(answered))
        };
        let path = ["shared", "plan.html"].map(str::to_owned);
        let whole = held(&ask, "files", &path, 0, u64::MAX).await;
        let Ok(Some(whole)) = whole else {
            panic!("the file did not read");
        };
        let parts = [vec![1; A_READ as usize], vec![2; 3]].concat();
        assert_eq!((whole.size, whole.bytes == parts), (long, true));
        let Ok(Some(only_which)) = held(&ask, "files", &path, 0, 0).await else {
            panic!("the file was not named");
        };
        assert_eq!(
            (only_which.version, only_which.bytes),
            (whole.version, vec![])
        );
        let gone = held(&ask, "files", &path[..1], 0, u64::MAX).await;
        assert!(matches!(gone, Ok(None)), "nothing is there");
    }
}
