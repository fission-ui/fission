use crate::blog::{blog_categories, load_blog_posts, BlogPost};
use crate::compatibility;
use crate::content::{load_goals, GoalDocument, GoalMeta};
use crate::design::DocsDesignSystem;
use crate::i18n;
use crate::navigation;
use crate::products::{product_routes, ProductRoute};
use crate::screens::{
    tutorial_categories, BlogArchive, BlogArchivePage, BlogArticlePage, CrateDetailPage,
    CrateDirectoryPage, DocumentationHub, GoalPage, HomePage, ShowcasePage, TutorialCategoryPage,
    TutorialsIndexPage, BLOG_POSTS_PER_PAGE, TUTORIALS_PER_PAGE,
};
use crate::state::DocsState;
use anyhow::{Context, Result};
use example_showcase::catalog::Example;
use fission::prelude::{DesignMode, DesignSystem};
use fission::site::FissionSite;
use std::collections::BTreeSet;
use std::path::Path;

const HOMEPAGE_PREVIEW_APP: &str = "rust-whatsapp-clone";

pub fn site_app() -> Result<FissionSite> {
    let project_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let goals = load_goals(project_dir.join("content/goals"))?;
    let blog_posts = load_blog_posts(project_dir.join("content/blog"))?;
    let article_categories = blog_categories(&blog_posts);
    let tutorials: Vec<GoalMeta> = goals.iter().map(|goal| goal.meta.clone()).collect();
    let categories = tutorial_categories(&tutorials);
    let hero_tutorial = goals
        .iter()
        .find(|goal| goal.meta.app == HOMEPAGE_PREVIEW_APP)
        .context("homepage preview tutorial is missing")?;
    let home_showcase = hero_tutorial
        .steps
        .last()
        .context("homepage showcase tutorial has no completed step")?;
    let hero_source = home_showcase
        .files
        .get("src/app.rs")
        .context("homepage showcase step is missing src/app.rs")?
        .clone();
    let hero_preview_url = home_showcase.preview_url(&hero_tutorial.meta.app);
    let homepage = HomePage::new(
        tutorials.clone(),
        hero_source,
        hero_preview_url,
        hero_tutorial.meta.path.clone(),
    );
    let packages =
        crate::registry::load_registry(&project_dir.join("data/fission-crates.sqlite3"))?;
    let products = product_routes();
    let env = i18n::environment();
    let mut site = FissionSite::new()
        .content_transform(crate::charts::expand_documentation_mdx)
        .user_css(crate::design::heading_css())
        .with_env(env.clone())
        .with_design_system::<DocsDesignSystem>(DesignMode::Light)
        .light_dark_themes(
            DocsDesignSystem::theme(DesignMode::Light),
            DocsDesignSystem::theme(DesignMode::Dark),
            DesignMode::Light,
        )
        .default_locale("en-GB")
        .locale_resolver(|context| {
            Ok(if context.route_path == "/es/" || context.route_path.starts_with("/es/") {
                "es-ES".into()
            } else {
                context.declared_locale.unwrap_or(context.default_locale).into()
            })
        })
        .route_widget::<DocsState, _>(
            "/",
            "Fission — Rust GUI framework for desktop, mobile and web",
            Some("Build native desktop, mobile and web applications in Rust from one shared product model with Fission.".to_string()),
            homepage.clone(),
        )
        .with_route_structured_data("/", homepage_structured_data())
        .route_widget::<DocsState, _>(
            "/es/",
            "Fission — interfaces de usuario en Rust para escritorio, móvil y web",
            Some("Crea aplicaciones de escritorio, móviles y web en Rust con Fission.".to_string()),
            homepage,
        )
        .route_widget::<DocsState, _>(
            "/docs/",
            "Documentation — Fission",
            Some("Learn to build applications with Fission through tutorials and reference material.".to_string()),
            DocumentationHub::new(tutorials.clone()),
        )
        .route_widget::<DocsState, _>(
            navigation::TUTORIALS,
            "Fission tutorials: build Rust apps and websites",
            Some("Build Rust apps and websites with Fission tutorials covering project setup, state, interaction and target-specific verification.".to_string()),
            TutorialsIndexPage::new(categories.clone()),
        )
        .with_route_structured_data(navigation::TUTORIALS, tutorials_structured_data(&categories));

    site = site
        .route_widget::<DocsState, _>(
            navigation::TRY_IN_BROWSER,
            "Try Fission in your browser — Rust app showcase",
            Some("Run seven Fission examples in your browser. Try state, asynchronous data, canvas editing, SQLite and device capabilities.".to_string()),
            ShowcasePage::new(None),
        )
        .with_route_structured_data(
            navigation::TRY_IN_BROWSER,
            showcase_structured_data(),
        );

    for example in Example::ALL {
        let key = format!("showcase.{}", example.slug());
        let title = format!("{} — {}", env.tr(&key), env.tr("showcase.page_title"));
        site = site.route_widget::<DocsState, _>(
            example.path(),
            title,
            Some(env.tr(&format!("{key}.about"))),
            ShowcasePage::new(Some(example)),
        );
    }

    for (prefix, title) in [
        ("", "Fission crates — Rust UI framework packages"),
        (
            "/es",
            "Crates de Fission — paquetes para interfaces en Rust",
        ),
    ] {
        site = site.route_widget::<DocsState, _>(
            format!("{prefix}/crates/"),
            title,
            None,
            CrateDirectoryPage::new(packages.clone()),
        );
        for package in &packages {
            site = site.route_widget::<DocsState, _>(
                format!("{prefix}/crates/{}/", package.name),
                format!("{} — Fission", package.name),
                Some(package.description.clone()),
                CrateDetailPage::new(package.clone()),
            );
        }
    }

    let blog_page_count = blog_posts.len().div_ceil(BLOG_POSTS_PER_PAGE);
    for page in 1..=blog_page_count {
        let path = blog_archive_path(navigation::BLOG, page);
        let start = (page - 1) * BLOG_POSTS_PER_PAGE;
        let posts = blog_posts[start..(start + BLOG_POSTS_PER_PAGE).min(blog_posts.len())]
            .iter()
            .map(BlogPost::summary)
            .collect();
        let archive = BlogArchive {
            title: if page == 1 {
                "Fission journal".to_string()
            } else {
                format!("Fission journal — page {page}")
            },
            description: "Release notes and engineering articles about building, testing, and shipping Rust applications with Fission.".to_string(),
            base_path: navigation::BLOG.to_string(),
            page,
            page_count: blog_page_count,
            posts,
            categories: article_categories.clone(),
            show_categories: true,
        };
        site = site
            .route_widget::<DocsState, _>(
                path.clone(),
                format!(
                    "{} — Rust engineering articles and release notes",
                    archive.title
                ),
                Some(archive.description.clone()),
                BlogArchivePage::new(archive.clone()),
            )
            .with_route_structured_data(path, blog_archive_structured_data(&archive, &blog_posts));
    }

    for category in &article_categories {
        let category_posts = blog_posts
            .iter()
            .filter(|post| post.categories.contains(&category.title))
            .collect::<Vec<_>>();
        let page_count = category_posts.len().div_ceil(BLOG_POSTS_PER_PAGE);
        for page in 1..=page_count {
            let path = blog_archive_path(&category.path, page);
            let start = (page - 1) * BLOG_POSTS_PER_PAGE;
            let posts = category_posts
                [start..(start + BLOG_POSTS_PER_PAGE).min(category_posts.len())]
                .iter()
                .map(|post| post.summary())
                .collect();
            let archive = BlogArchive {
                title: format!("{} articles", category.title),
                description: blog_category_description(&category.title).to_string(),
                base_path: category.path.clone(),
                page,
                page_count,
                posts,
                categories: article_categories.clone(),
                show_categories: true,
            };
            site = site
                .route_widget::<DocsState, _>(
                    path.clone(),
                    format!("{} — Fission blog", archive.title),
                    Some(archive.description.clone()),
                    BlogArchivePage::new(archive.clone()),
                )
                .with_route_structured_data(
                    path,
                    blog_archive_structured_data(&archive, &blog_posts),
                );
        }
    }

    // Keep existing tag links useful: they remain filtered archives, not broad
    // redirects that discard the topic the reader actually asked for.
    let tags = blog_posts
        .iter()
        .flat_map(|post| post.tags.iter())
        .collect::<BTreeSet<_>>();
    for tag in tags {
        let tagged = blog_posts
            .iter()
            .filter(|post| post.tags.contains(tag))
            .collect::<Vec<_>>();
        let page_count = tagged.len().div_ceil(BLOG_POSTS_PER_PAGE);
        let base_path = format!("/blog/tags/{}/", tag.to_ascii_lowercase().replace(' ', "-"));
        for page in 1..=page_count {
            let start = (page - 1) * BLOG_POSTS_PER_PAGE;
            let archive = BlogArchive {
                title: format!("{tag} articles"),
                description: format!("Fission engineering articles about {tag}."),
                base_path: base_path.clone(),
                page,
                page_count,
                posts: tagged[start..(start + BLOG_POSTS_PER_PAGE).min(tagged.len())]
                    .iter()
                    .map(|post| post.summary())
                    .collect(),
                categories: article_categories.clone(),
                show_categories: true,
            };
            let path = blog_archive_path(&base_path, page);
            site = site
                .route_widget::<DocsState, _>(
                    path.clone(),
                    format!("{} — Fission blog", archive.title),
                    Some(archive.description.clone()),
                    BlogArchivePage::new(archive.clone()),
                )
                .with_route_structured_data(
                    path,
                    blog_archive_structured_data(&archive, &blog_posts),
                );
        }
    }

    for (index, post) in blog_posts.iter().enumerate() {
        let older = blog_posts.get(index + 1).map(BlogPost::summary);
        let newer = index
            .checked_sub(1)
            .and_then(|previous| blog_posts.get(previous))
            .map(BlogPost::summary);
        let path = post.path.clone();
        site = site
            .route_widget::<DocsState, _>(
                path.clone(),
                format!("{} — Fission blog", post.title),
                Some(post.description.clone()),
                BlogArticlePage::new(post.clone(), older, newer),
            )
            .with_route_structured_data(path, blog_post_structured_data(post));
    }

    for category in &categories {
        for page in 1..=category.page_count() {
            let path = category.route(page);
            let page_label = if category.page_count() > 1 {
                format!(" — page {page}")
            } else {
                String::new()
            };
            site = site
                .route_widget::<DocsState, _>(
                    path.clone(),
                    format!(
                        "{} — Fission tutorials{page_label}",
                        category_title(&category.slug)
                    ),
                    Some(category_description(&category.slug).to_string()),
                    TutorialCategoryPage::new(category.clone(), page),
                )
                .with_route_structured_data(path, category_structured_data(category, page));
        }
    }

    for goal in goals {
        let path = goal.meta.path.clone();
        site = site
            .route_widget::<DocsState, _>(
                path.clone(),
                format!("{} — Fission tutorial", goal.meta.title),
                Some(goal.meta.description.clone()),
                GoalPage::new(goal.clone(), tutorials.clone()),
            )
            .with_route_structured_data(path, goal_structured_data(&goal));

        for alias in &goal.meta.aliases {
            site = site.route_widget::<DocsState, _>(
                alias.clone(),
                goal.meta.title.clone(),
                Some(goal.meta.description.clone()),
                GoalPage::new(goal.clone(), tutorials.clone()),
            );
        }
    }

    for product in &products {
        let path = product.path;
        site = site
            .route_widget::<DocsState, _>(
                path,
                product.title,
                Some(product.description.to_string()),
                crate::screens::ProductPage::new(product.clone(), products.clone()),
            )
            .with_route_structured_data(path, product_structured_data(product));
    }
    compatibility::preserve_legacy_routes(site, project_dir, &blog_posts)
}

fn product_structured_data(product: &ProductRoute) -> [String; 1] {
    [serde_json::json!({
        "@context": "https://schema.org",
        "@type": "WebPage",
        "name": product.title,
        "description": product.description,
        "url": format!("https://fission.rs{}", product.path),
        "about": {
            "@type": "SoftwareApplication",
            "name": "Fission",
            "applicationCategory": "DeveloperApplication",
            "operatingSystem": "macOS, Windows, Linux, Android, iOS, Web, Terminal, Static site and SSR"
        }
    })
    .to_string()]
}

fn homepage_structured_data() -> [String; 1] {
    [serde_json::json!({
        "@context": "https://schema.org",
        "@type": "SoftwareApplication",
        "name": "Fission",
        "applicationCategory": "DeveloperApplication",
        "operatingSystem": "macOS, Windows, Linux, Android, iOS, Web, Terminal, Static site and SSR",
        "description": "A Rust GUI framework for building desktop, mobile and web apps from one shared product model.",
        "license": "https://www.apache.org/licenses/LICENSE-2.0",
        "url": "https://fission.rs/"
    })
    .to_string()]
}

fn tutorials_structured_data(categories: &[crate::screens::TutorialCategory]) -> [String; 1] {
    [serde_json::json!({
        "@context": "https://schema.org",
        "@type": "CollectionPage",
        "name": "Fission tutorials: build Rust apps and websites",
        "description": "Step-by-step Fission tutorials for building complete Rust apps and websites.",
        "url": format!("https://fission.rs{}", navigation::TUTORIALS),
        "mainEntity": {
            "@type": "ItemList",
            "itemListElement": categories.iter().enumerate().map(|(index, category)| serde_json::json!({
                "@type": "ListItem",
                "position": index + 1,
                "name": category_title(&category.slug),
                "url": format!("https://fission.rs{}", category.route(1))
            })).collect::<Vec<_>>()
        }
    })
    .to_string()]
}

fn category_title(slug: &str) -> &'static str {
    match slug {
        "projects" => "Rust app and website projects",
        "mobile-setup" => "Set up Android and iOS development",
        "android" => "Android app tutorials",
        "ios" => "iOS app tutorials",
        "shared-mobile" => "Cross-platform mobile app tutorials",
        _ => "Fission tutorials",
    }
}

fn category_description(slug: &str) -> &'static str {
    match slug {
        "projects" => "Build complete Rust apps and websites with step-by-step Fission tutorials. Learn how to shape interfaces, manage state, handle routes and ship a working result.",
        "mobile-setup" => "Prepare a Rust development environment for Android or iOS, including the platform tools needed to build and run Fission apps.",
        "android" => "Build, test and release Android apps in Rust with Fission. These practical tutorials cover layouts, state, navigation, device features and Android packaging.",
        "ios" => "Build, test and release iOS apps in Rust with Fission. Follow practical tutorials for iPhone and iPad layouts, state, permissions, device features and TestFlight.",
        "shared-mobile" => "Build cross-platform mobile apps for Android and iOS with shared Rust components, offline workflows, device capabilities and responsive dashboards.",
        _ => "Step-by-step tutorials for building applications with Rust and Fission.",
    }
}

fn blog_archive_path(base_path: &str, page: usize) -> String {
    if page <= 1 {
        base_path.to_string()
    } else {
        format!("{}page/{page}/", base_path)
    }
}

fn blog_category_description(category: &str) -> &'static str {
    match category {
        "Releases" => "Fission framework release posts. Read what each version changes, why it matters, and how to upgrade.",
        "Project" => "Engineering notes about the design decisions, platform work, and product direction behind Fission.",
        "Migration" => "Practical migration guidance for teams moving existing applications toward Rust and Fission.",
        _ => "Engineering articles and release notes from the Fission team.",
    }
}

fn blog_archive_structured_data(archive: &BlogArchive, all_posts: &[BlogPost]) -> [String; 1] {
    [serde_json::json!({
        "@context": "https://schema.org",
        "@type": "CollectionPage",
        "name": archive.title,
        "description": archive.description,
        "url": format!("https://fission.rs{}", blog_archive_path(&archive.base_path, archive.page)),
        "mainEntity": {
            "@type": "ItemList",
            "itemListElement": archive.posts.iter().enumerate().map(|(index, post)| serde_json::json!({
                "@type": "ListItem",
                "position": index + 1,
                "name": post.title,
                "url": format!("https://fission.rs{}", post.path)
            })).collect::<Vec<_>>()
        },
        "numberOfItems": if archive.base_path == navigation::BLOG {
            all_posts.len()
        } else {
            all_posts.iter().filter(|post| {
                let category = archive.title.split_whitespace().next().unwrap_or_default();
                post.categories.iter().any(|item| item.eq_ignore_ascii_case(category))
            }).count()
        }
    })
    .to_string()]
}

fn blog_post_structured_data(post: &BlogPost) -> [String; 1] {
    let authors = post
        .authors
        .iter()
        .map(|author| match author.as_str() {
            "fission" => serde_json::json!({ "@type": "Organization", "name": "Fission Team" }),
            "courtney" | "courtney-robinson" => {
                serde_json::json!({ "@type": "Person", "name": "Courtney Robinson" })
            }
            other => serde_json::json!({ "@type": "Person", "name": other }),
        })
        .collect::<Vec<_>>();
    [serde_json::json!({
        "@context": "https://schema.org",
        "@type": "BlogPosting",
        "headline": post.title,
        "description": post.description,
        "datePublished": post.published,
        "author": authors,
        "articleSection": post.categories,
        "keywords": post.tags,
        "mainEntityOfPage": format!("https://fission.rs{}", post.path),
        "publisher": {
            "@type": "Organization",
            "name": "Fission",
            "url": "https://fission.rs/"
        }
    })
    .to_string()]
}

fn showcase_structured_data() -> [String; 1] {
    [serde_json::json!({
        "@context": "https://schema.org",
        "@type": "WebApplication",
        "name": "Fission Rust and WebAssembly app showcase",
        "url": format!("https://fission.rs{}", navigation::TRY_IN_BROWSER),
        "applicationCategory": "DeveloperApplication",
        "operatingSystem": "Web",
        "browserRequirements": "A modern browser with WebAssembly support",
        "description": "Explore interactive Rust applications and reusable widgets built with Fission and compiled to WebAssembly.",
        "isAccessibleForFree": true,
        "inLanguage": "en-GB",
        "publisher": {
            "@type": "Organization",
            "name": "Fission",
            "url": "https://fission.rs/"
        }
    })
    .to_string()]
}

fn category_structured_data(
    category: &crate::screens::TutorialCategory,
    page: usize,
) -> [String; 1] {
    [serde_json::json!({
        "@context": "https://schema.org",
        "@type": "CollectionPage",
        "name": category_title(&category.slug),
        "description": category_description(&category.slug),
        "url": format!("https://fission.rs{}", category.route(page)),
        "mainEntity": {
            "@type": "ItemList",
            "itemListElement": category.tutorials
                .iter()
                .skip((page.saturating_sub(1)) * TUTORIALS_PER_PAGE)
                .take(TUTORIALS_PER_PAGE)
                .enumerate()
                .map(|(index, tutorial)| serde_json::json!({
                    "@type": "ListItem",
                    "position": (page - 1) * TUTORIALS_PER_PAGE + index + 1,
                    "name": tutorial.title,
                    "url": format!("https://fission.rs{}", tutorial.path)
                }))
                .collect::<Vec<_>>()
        }
    })
    .to_string()]
}

fn goal_structured_data(goal: &GoalDocument) -> [String; 1] {
    [serde_json::json!({
        "@context": "https://schema.org",
        "@type": "HowTo",
        "name": goal.meta.title.clone(),
        "description": goal.meta.description.clone(),
        "totalTime": duration_iso8601(&goal.meta),
        "step": goal.steps.iter().map(|step| serde_json::json!({
            "@type": "HowToStep",
            "name": step.title.clone(),
            "url": format!("https://fission.rs{}#{}", goal.meta.path, step.id)
        })).collect::<Vec<_>>()
    })
    .to_string()]
}

fn duration_iso8601(meta: &GoalMeta) -> Option<String> {
    let normalized = meta.duration.trim().to_ascii_lowercase();
    let (value, unit) = normalized.split_once(' ')?;
    let value = value.parse::<u32>().ok()?;
    let suffix = match unit.trim_end_matches('s') {
        "minute" | "min" => "M",
        "hour" | "hr" => "H",
        _ => return None,
    };
    Some(format!("PT{value}{suffix}"))
}
