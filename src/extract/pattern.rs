//! Glob (`*`, `**`, `?`) and name pattern (`*`) matching without external crates.
//! Rules: docs/design/config.md.

/// Matches a name pattern where `*` matches any sequence of characters (including empty).
#[cfg_attr(
    not(any(feature = "lang-cpp", feature = "lang-csharp")),
    allow(dead_code)
)]
pub fn match_name(pattern: &str, text: &str) -> bool {
    match_star(pattern.as_bytes(), text.as_bytes())
}

/// Case-insensitive version of [`match_name`], used for `exclude_namespaces`.
#[cfg_attr(
    not(any(feature = "lang-cpp", feature = "lang-csharp")),
    allow(dead_code)
)]
pub fn match_name_icase(pattern: &str, text: &str) -> bool {
    let p = pattern.to_lowercase();
    let t = text.to_lowercase();
    match_star(p.as_bytes(), t.as_bytes())
}

#[cfg_attr(
    not(any(feature = "lang-cpp", feature = "lang-csharp")),
    allow(dead_code)
)]
fn match_star(pat: &[u8], text: &[u8]) -> bool {
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_p = None;
    let mut star_t = 0usize;

    while ti < text.len() {
        if pi < pat.len() && pat[pi] == b'*' {
            star_p = Some(pi);
            pi += 1;
            star_t = ti;
        } else if pi < pat.len() && pat[pi] == text[ti] {
            pi += 1;
            ti += 1;
        } else if let Some(sp) = star_p {
            pi = sp + 1;
            star_t += 1;
            ti = star_t;
        } else {
            return false;
        }
    }

    while pi < pat.len() && pat[pi] == b'*' {
        pi += 1;
    }
    pi == pat.len()
}

/// Matches a path glob (`*` except `/`, `**` across folders, `?` single non-`/` char).
/// Both `glob` and `path` use `/` separators and are matched case-sensitively.
pub fn match_glob(glob: &str, path: &str) -> bool {
    let g_segs: Vec<&str> = if glob.is_empty() {
        Vec::new()
    } else {
        glob.split('/').collect()
    };
    let p_segs: Vec<&str> = if path.is_empty() {
        Vec::new()
    } else {
        path.split('/').collect()
    };
    match_segments(&g_segs, &p_segs)
}

fn match_segments(g: &[&str], p: &[&str]) -> bool {
    let (gl, pl) = (g.len(), p.len());
    let mut dp = vec![vec![false; pl + 1]; gl + 1];
    dp[0][0] = true;

    for i in 1..=gl {
        if g[i - 1] == "**" {
            dp[i][0] = dp[i - 1][0];
            for j in 1..=pl {
                dp[i][j] = dp[i - 1][j] || dp[i][j - 1];
            }
        } else {
            for j in 1..=pl {
                if dp[i - 1][j - 1] && match_segment(g[i - 1], p[j - 1]) {
                    dp[i][j] = true;
                }
            }
        }
    }
    dp[gl][pl]
}

fn match_segment(pat: &str, seg: &str) -> bool {
    let p: Vec<char> = pat.chars().collect();
    let s: Vec<char> = seg.chars().collect();
    let (mut pi, mut si) = (0usize, 0usize);
    let mut star_p = None;
    let mut star_s = 0usize;

    while si < s.len() {
        if pi < p.len() && p[pi] == '*' {
            star_p = Some(pi);
            pi += 1;
            star_s = si;
        } else if pi < p.len() && (p[pi] == '?' || p[pi] == s[si]) {
            pi += 1;
            si += 1;
        } else if let Some(sp) = star_p {
            pi = sp + 1;
            star_s += 1;
            si = star_s;
        } else {
            return false;
        }
    }

    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_patterns() {
        assert!(match_name("*", "ANYTHING"));
        assert!(match_name("MY_*_API", "MY_CORE_API"));
        assert!(match_name("MY_*_API", "MY__API"));
        assert!(!match_name("MY_*_API", "MY_CORE_APIS"));
        assert!(match_name("*_H", "FOO_H"));
        assert!(!match_name("*_H", "FOO_HPP"));
        assert!(match_name_icase("*detail", "Detail"));
        assert!(match_name_icase("*detail", "MyDetail"));
        assert!(!match_name_icase("*detail", "DetailExtra"));
    }

    #[test]
    fn path_globs() {
        assert!(match_glob("**/*.h", "foo.h"));
        assert!(match_glob("**/*.h", "a/b/foo.h"));
        assert!(!match_glob("**/*.h", "a/b/foo.cpp"));
        assert!(match_glob("*.h", "foo.h"));
        assert!(!match_glob("*.h", "a/foo.h"));
        assert!(match_glob("a/**/b.h", "a/b.h"));
        assert!(match_glob("a/**/b.h", "a/x/y/b.h"));
        assert!(match_glob("a/?.h", "a/x.h"));
        assert!(!match_glob("a/?.h", "a/xy.h"));
        assert!(match_glob("internal/**", "internal/a/b.h"));
        assert!(!match_glob("internal/**", "public/a/b.h"));
    }
}
