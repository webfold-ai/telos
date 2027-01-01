use wirefold::content::{parse_cid, projection};
pub struct Native;
impl crate::ProjectionCodec for Native {
    fn transform(
        &self,
        scope: &str,
        source: &str,
        recipe: &str,
        count: u64,
        root: Option<&str>,
        bytes: &[u8],
    ) -> Option<Vec<u8>> {
        let ctx = projection::Context::new(scope, source, recipe, count).ok()?;
        if let Some(root) = root {
            let v: serde_json::Value = projection::open(parse_cid(root).ok()?, bytes, ctx).ok()?;
            return serde_json::to_vec(&v).ok();
        }
        let value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
        let (cid, block) = projection::seal(ctx, &value).ok()?;
        let mut framed = format!("{cid}\n").into_bytes();
        framed.extend(block);
        Some(framed)
    }
}
