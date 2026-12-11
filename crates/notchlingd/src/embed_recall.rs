use std::sync::Arc;

use notchling_engine::bots::personal::recall::RecallEmbed;
use notchling_engine::search::embed::helper::HelperEmbedder;
use notchling_engine::search::embed::Embedder;
use notchling_engine::search::hybrid::Semantic;

use super::{EmbedOps, Granite};

struct HelperRecall(Arc<HelperEmbedder>);

impl RecallEmbed for HelperRecall {
    fn model(&self) -> String {
        self.0.model().0.clone()
    }

    fn query(&self, text: &str) -> Option<Vec<f32>> {
        self.0.embed_query(text).ok()
    }

    fn index(&self, texts: &[&str]) -> Option<Vec<Vec<f32>>> {
        self.0.embed_batch(texts).ok()
    }
}

struct InlineRecall(Arc<dyn Embedder>);

impl RecallEmbed for InlineRecall {
    fn model(&self) -> String {
        self.0.model().0.clone()
    }

    fn query(&self, text: &str) -> Option<Vec<f32>> {
        self.0.embed(&[text]).ok()?.pop()
    }

    fn index(&self, texts: &[&str]) -> Option<Vec<Vec<f32>>> {
        self.0.embed(texts).ok()
    }
}

impl EmbedOps {
    pub fn recall_embed(&self) -> Option<Arc<dyn RecallEmbed>> {
        if !matches!(self.state(), Semantic::Ready | Semantic::Indexing) {
            return None;
        }
        match &self.current()?.granite {
            Some(Granite::Helper(h)) => Some(Arc::new(HelperRecall(h.clone()))),
            Some(Granite::Inline(e)) => Some(Arc::new(InlineRecall(e.clone()))),
            None => None,
        }
    }
}
