#!/bin/sh
set -eu

site_root="${1:-website/dist/site}"
homepage="$site_root/index.html"
wrap="$site_root/blog/rust-gui-wrap-2026/index.html"
sitemap="$site_root/sitemap.xml"
robots="$site_root/robots.txt"
llms="$site_root/llms.txt"

fail() {
  printf 'homepage SEO check failed: %s\n' "$1" >&2
  exit 1
}

test -f "$homepage" || fail "missing $homepage"
test -f "$wrap" || fail "missing the 2026 Wrap article"
test -f "$sitemap" || fail "missing $sitemap"
test -f "$robots" || fail "missing $robots"
test -s "$llms" || fail "missing or empty $llms"
# The site builder validates links in HTML, but not in plain-text assets.
perl -0777 -e '
  my $root = shift;
  my $guide = <>;
  die "missing llms.txt title or summary\n" unless $guide =~ /^# Fission\n\n> Fission /;
  my %links;
  while ($guide =~ m{\]\(https://fission\.rs(/[^)]+)\)}g) {
    my $route = $1;
    die "missing llms.txt destination: $route\n" unless -s "$root${route}index.html";
    $links{$route} = 1;
  }
  for my $route (qw(/blog/build-android-and-ios-apps-in-rust/
                    /blog/test-a-mobile-app-with-fission-livetest/
                    /docs/release-and-distribute/app-stores/)) {
    die "missing llms.txt guide: $route\n" unless $links{$route};
  }
' "$site_root" "$llms" || fail "invalid llms.txt"
for asset in tour/fonts.css tour/home.css tour/wrap.css tour/home.js tour/data.js tour/guide.js tour/download.js \
  fonts/fission/space-grotesk-latin-wght-normal.woff2 fonts/fission/dm-mono-latin-400-normal.woff2; do
  test -s "$site_root/$asset" || fail "missing or empty $asset"
done

for page in "$homepage" "$site_root/es/index.html"; do
  grep -Fq 'tour/home.js"' "$page" || fail "missing tour module in $page"
  grep -Fq 'id="tour-data"' "$page" || fail "missing calculator project in $page"
  grep -Fq 'href="https://cacydil.pl/"' "$page" || fail "missing Cacydil case study in $page"
done
grep -Fq 'tour/wrap.css"' "$wrap" || fail "missing Wrap stylesheet"
if grep -Fq 'tour/home.js"' "$wrap"; then
  fail "the article should not load the calculator"
fi

grep -Fq '<title>Fission — Rust GUI framework for Android, iOS, desktop and web</title>' "$homepage" ||
  fail "unexpected title"
grep -Fq '<meta name="description" content="Build native Android, iOS and desktop apps in Rust.' "$homepage" ||
  fail "missing search-focused description"
grep -Fq '<link rel="canonical" href="https://fission.rs/">' "$homepage" ||
  fail "missing homepage canonical URL"

h1_count="$(grep -o '<h1[ >]' "$homepage" | wc -l | tr -d ' ')"
test "$h1_count" = "1" || fail "expected one H1, found $h1_count"
perl -0777 -e '
  my $html = <>;
  $html =~ m{<h1\b[^>]*>(.*?)</h1>}s or exit 1;
  my $body = $1;
  exit 1 if $body =~ /<div\b/;
  $body =~ s/<[^>]+>/ /g;
  $body =~ s/\s+/ /g;
  exit($body =~ /Build, test and ship native cross-platform apps in Rust\./ ? 0 : 1);
' "$homepage" || fail "H1 is empty, malformed or off-topic"

h2_count="$(grep -o '<h2[ >]' "$homepage" | wc -l | tr -d ' ')"
test "$h2_count" -ge 5 || fail "expected at least five H2 sections, found $h2_count"

grep -Fq '"@type":"SoftwareApplication"' "$homepage" ||
  fail "missing SoftwareApplication JSON-LD"
grep -Fq '<loc>https://fission.rs/</loc>' "$sitemap" || fail "homepage missing from sitemap"
grep -Fq 'Allow: /' "$robots" || fail "robots policy does not allow crawling"

perl -0777 -e '
  my $html = <>;
  while ($html =~ /<img\b([^>]*)>/sg) {
    exit 1 unless $1 =~ /\balt=/;
  }
' "$homepage" || fail "homepage image is missing alt text"

perl -0777 -e '
  my $html = <>;
  for my $expected (
    [qr/Docs/, qr{href="docs/"}],
    [qr/Android tutorials/, qr{href="blog/categories/tutorials/android/"}],
    [qr/iOS tutorials/, qr{href="blog/categories/tutorials/ios/"}],
    [qr/Run the examples/, qr{href="showcase/"}],
    [qr/Read the 2026 Wrap/, qr{href="blog/rust-gui-wrap-2026/"}],
  ) {
    my ($text, $href) = @$expected;
    my $found = 0;
    pos($html) = 0;
    while ($html =~ /<a\b([^>]*)>(.*?)<\/a>/sg) {
      my ($attrs, $body) = ($1, $2);
      $body =~ s/<[^>]+>/ /g;
      if ($attrs =~ $href && $body =~ $text) {
        $found = 1;
        last;
      }
    }
    exit 1 unless $found;
  }
' "$homepage" || fail "missing a descriptive internal homepage link"

for page in "$homepage" "$wrap"; do
  if grep -Eq 'noindex|fission-homepage-concept\.html|rust-gui-wrap-2026\.html' "$page"; then
    fail "proposal-only metadata or link left in $page"
  fi
done
grep -Fq 'data-fission-client-action="guide:start"' "$homepage" ||
  fail "missing Get started guide"
grep -Fq '<link rel="canonical" href="https://fission.rs/blog/rust-gui-wrap-2026/">' "$wrap" ||
  fail "missing Wrap canonical URL"
grep -Fq '"@type":"BlogPosting"' "$wrap" || fail "missing Wrap BlogPosting JSON-LD"
grep -Fq '<loc>https://fission.rs/blog/rust-gui-wrap-2026/</loc>' "$sitemap" ||
  fail "Wrap missing from sitemap"
for survey in 'www.boringcactus.com/2025/' 'blog.wybxc.cc/blog/rust-gui-survey-2026/'; do
  grep -Fq "$survey" "$wrap" || fail "Wrap missing source: $survey"
  if grep -Fq "$survey" "$homepage"; then
    fail "survey links belong in the article"
  fi
done

printf 'homepage SEO check passed: %s\n' "$homepage"
