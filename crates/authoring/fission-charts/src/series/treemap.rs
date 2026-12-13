use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TreemapNode {
    pub name: String,
    pub value: f32,
    pub children: Vec<TreemapNode>,
}

impl TreemapNode {
    /// A branch represents its children, not its own value plus the children.
    /// Both sunbursts and treemaps accept parents with an omitted (zero) total.
    pub(crate) fn weight(&self) -> f32 {
        let children: f32 = self.children.iter().map(Self::weight).sum();
        if children > 0.0 {
            children.min(f32::MAX)
        } else if self.value.is_finite() {
            self.value.max(0.0)
        } else {
            0.0
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TreemapSeries {
    pub name: String,
    pub data: Vec<TreemapNode>,
}

impl TreemapSeries {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.into(),
            data: Vec::new(),
        }
    }

    pub fn data(mut self, data: Vec<TreemapNode>) -> Self {
        self.data = data;
        self
    }
}

impl Into<super::Series> for TreemapSeries {
    fn into(self) -> super::Series {
        super::Series::Treemap(self)
    }
}
