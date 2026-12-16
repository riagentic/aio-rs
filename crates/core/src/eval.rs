//! A small internal EvalExt for the kit's hidden JS/Redux glue (the public
//! `aio::ui::EvalExt` lives in aio-rs-ui).
use serde::Serialize;
use serde::de::DeserializeOwned;

#[allow(dead_code)]
pub(crate) enum EvalError {
    Finished(String),
    Serialization(String),
}

pub(crate) trait EvalExt {
    fn send(&self, v: impl Serialize) -> Result<(), EvalError>;
    fn recv<T: DeserializeOwned>(&mut self) -> impl Future<Output = Result<T, EvalError>>;
}

impl EvalExt for air::Eval {
    fn send(&self, v: impl Serialize) -> Result<(), EvalError> {
        let json = serde_json::to_string(&v).map_err(|e| EvalError::Serialization(e.to_string()))?;
        self.send_json(&json).map_err(EvalError::Finished)
    }

    fn recv<T: DeserializeOwned>(&mut self) -> impl Future<Output = Result<T, EvalError>> {
        let next = self.recv_sent();
        async move {
            match next.await.map_err(EvalError::Finished)? {
                air::Sent::Json(json) => {
                    serde_json::from_str(&json).map_err(|e| EvalError::Serialization(e.to_string()))
                }
                air::Sent::Bytes(_) => Err(EvalError::Serialization("the script sent bytes".into())),
            }
        }
    }
}
