//! A program asked in its own words, by the interface its code carries: the app holds no program's shapes.
use super::*;
use crate::backend::blobs::Fetch;
use crate::backend::views::Component;
use borsh_json::Interface;
use noded_client::Asked;
use serde_json::Value;

impl Node {
    /// How `program` is asked and how it answers, as the code that runs now carries it; `None` where it says nothing
    /// of that.
    pub(in crate::runtime::kernel) async fn interface(
        &self,
        program: &str,
    ) -> Result<Option<Interface>, Fetch> {
        let Some((code, false)) = self.roster().code(program) else {
            return Ok(None);
        };
        let network = self.on.get();
        let Some(components) = network.and_then(|network| network.components()) else {
            return Ok(None);
        };
        let signer = self.signer();
        components.indexed(&code, &self.network, &*signer).await?;
        let read = components.one(code, false, Component::Schema, |_, _| {});
        let Some((section, _)) = read.await? else {
            return Ok(None);
        };
        let read = rt::task::blocking(move || Interface::read(section.code().bytes).ok());
        Ok(read.await.ok().flatten())
    }

    /// What `program` answers `query`: `None` where its interface has no such query or does not read the answer.
    pub(in crate::runtime::kernel) async fn asked(
        &self,
        program: &str,
        interface: &Interface,
        query: &Value,
    ) -> Result<Option<Value>, Asked> {
        let Ok(payload) = interface.encode_query(query) else {
            return Ok(None);
        };
        let signer = self.signer();
        let (layer, network) = (backend::Layer::Confirmed, self.network.as_bytes());
        let asked = (self.client).query(layer, &*signer, network, program, payload);
        Ok(interface.decode_reply(&asked.await?).ok())
    }
}
