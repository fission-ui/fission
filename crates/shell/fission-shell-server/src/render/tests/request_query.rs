use super::*;

#[test]
fn revalidated_cache_key_normalizes_query_order() {
    let cache = Arc::new(MokaCache::default());
    let app = FissionServerApp::new("Test").route_widget::<TestState, _>(
        "/search",
        "Search",
        None,
        WebRouteMode::Revalidated(RevalidationPolicy::new(Duration::from_secs(60)).tag("search")),
        TestPage("Hello query cache"),
    );
    let renderer = ServerRenderer::new(app).with_cache(cache.clone());
    let mut first = ServerRequest::get("/search");
    first.query.insert("b".to_string(), "2".to_string());
    first.query.insert("a".to_string(), "1".to_string());
    let mut second = ServerRequest::get("/search");
    second.query.insert("a".to_string(), "1".to_string());
    second.query.insert("b".to_string(), "2".to_string());

    let env = default_render_env(&renderer);
    let first_key = renderer.cache_key_for_route(&renderer.routes()[0], &first, &env);
    assert_eq!(
        renderer.handle(first).unwrap().cache_status,
        Some(Freshness::Expired)
    );
    assert_eq!(
        renderer.handle(second).unwrap().cache_status,
        Some(Freshness::Fresh)
    );
    assert!(cache.contains_fresh(&first_key, SystemTime::now()).unwrap());
}

#[test]
fn revalidated_pages_vary_by_original_query_even_when_maps_match() {
    let app = FissionServerApp::new("Test").route_widget_with_state::<PathState, _, _>(
        "/search",
        "Search",
        None,
        WebRouteMode::Revalidated(RevalidationPolicy::new(Duration::from_secs(60))),
        PathPage,
        |ctx| {
            let first = ctx
                .request
                .raw_query()
                .and_then(|query| query.split('&').next());
            Ok(PathState {
                route_path: format!("first parameter: [{}]", first.unwrap_or("absent")),
            })
        },
    );
    let renderer = Arc::new(ServerRenderer::new(app).with_cache(Arc::new(MokaCache::default())));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    for (uri, expected) in [
        ("/search", "absent"),
        ("/search?", ""),
        ("/search?tag=red&tag=blue", "tag=red"),
        ("/search?tag=green&tag=blue", "tag=green"),
        ("/search?tag=blue", "tag=blue"),
    ] {
        for cached in [false, true] {
            let request = hyper::Request::get(uri).body(hyper::Body::empty()).unwrap();
            let response = runtime
                .block_on(crate::hyper_adapter::handle(renderer.clone(), request))
                .unwrap();
            assert_eq!(response.status(), 200);
            assert_eq!(response.headers().contains_key("x-fission-cache"), cached);
            let body = runtime
                .block_on(hyper::body::to_bytes(response.into_body()))
                .unwrap();
            assert!(std::str::from_utf8(&body)
                .unwrap()
                .contains(&format!("first parameter: [{expected}]")));
        }
    }
}

#[test]
fn revalidated_cache_key_keeps_map_entry_boundaries_with_or_without_raw_query() {
    let app = FissionServerApp::new("Test").route_widget::<TestState, _>(
        "/search",
        "Search",
        None,
        WebRouteMode::Revalidated(RevalidationPolicy::new(Duration::from_secs(60))),
        TestPage("Search"),
    );
    let renderer = ServerRenderer::new(app);
    let env = default_render_env(&renderer);
    let route = &renderer.routes()[0];
    for raw in [None, Some("tag=red&sort=asc")] {
        let mut first = ServerRequest::get("/search");
        first.raw_query = raw.map(str::to_owned);
        first.query.insert("sort".into(), "asc&tag=red".into());
        let mut second = first.clone();
        second.query.insert("sort".into(), "asc".into());
        second.query.insert("tag".into(), "red".into());
        assert_ne!(
            renderer.cache_key_for_route(route, &first, &env),
            renderer.cache_key_for_route(route, &second, &env)
        );
    }
}
