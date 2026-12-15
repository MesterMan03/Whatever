use serde_json::Value;

pub(super) struct Microphone;
impl Microphone {
    pub(super) fn call(&mut self, _: &str, request: &Value) -> anyhow::Result<Value> {
        if request["action"] == "granted" {
            return Ok(Value::Bool(false));
        }
        anyhow::bail!("Microphone input is unavailable in web builds")
    }
    pub(super) fn focus(&mut self, _: bool) {}
    pub(super) fn expire(&mut self) {}
    pub(super) fn remove(&mut self, _: &str) {}
}
