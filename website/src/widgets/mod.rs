mod blog_post_card;
mod crate_card;
mod goal_intro;
mod goal_sidebar;
mod goal_step;
mod goal_toc;
mod guide_card;
mod hub_path_step;
mod hub_sidebar;
mod hub_starter_code;
mod hub_task_card;
mod product_benefit;
mod product_link_card;
mod site_footer;
mod site_header;
pub(crate) mod tour;
mod tutorial_list_item;

pub(crate) use blog_post_card::BlogPostCard;
pub(crate) use crate_card::CrateCard;
pub use goal_intro::GoalIntro;
pub use goal_sidebar::GoalSidebar;
pub use goal_step::GoalStepSection;
pub use goal_toc::GoalToc;
pub use hub_sidebar::HubSidebar;
pub(crate) use product_benefit::ProductBenefit;
pub(crate) use product_link_card::ProductLinkCard;
pub use site_footer::SiteFooter;
pub use site_header::SiteHeader;
pub(crate) use tutorial_list_item::TutorialListItem;

pub(crate) use guide_card::GuideCard;
pub(crate) use hub_path_step::HubPathStep;
pub(crate) use hub_starter_code::HubStarterCode;
pub(crate) use hub_task_card::HubTaskCard;

use fission::prelude::{Text, TextContent};

pub(crate) fn copy(key: &str) -> Text {
    Text::new(TextContent::Key(key.into()))
}
