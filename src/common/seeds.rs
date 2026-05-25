/// Returns seed repository full names (`"owner/repo"`) for the requested languages.
///
/// Seeds prime the social-graph BFS: the crawler fetches their stargazers and
/// watchers as an initial set of GitHub users to expand from.
pub fn get_seed_repos(active_languages: &[String]) -> Vec<&'static str> {
    let mut seeds = Vec::new();

    for lang in active_languages {
        match lang.to_lowercase().as_str() {
            "java" => {
                seeds.push("spring-projects/spring-boot");
                seeds.push("iluwatar/java-design-patterns");
                seeds.push("elastic/elasticsearch");
                seeds.push("square/retrofit");
                seeds.push("google/guava");
            }
            "rust" => {
                seeds.push("tokio-rs/tokio");
                seeds.push("rust-lang/rust");
                seeds.push("serde-rs/serde");
                seeds.push("actix/actix-web");
            }
            "python" => {
                seeds.push("django/django");
                seeds.push("keras-team/keras");
                seeds.push("psf/requests");
                seeds.push("pallets/flask");
                seeds.push("numpy/numpy");
            }
            "go" => {
                seeds.push("golang/go");
                seeds.push("gin-gonic/gin");
                seeds.push("kubernetes/kubernetes");
                seeds.push("moby/moby");
            }
            "cpp" | "c++" => {
                seeds.push("tensorflow/tensorflow");
                seeds.push("electron/electron");
                seeds.push("opencv/opencv");
                seeds.push("BVLC/caffe");
            }
            "c" => {
                seeds.push("torvalds/linux");
                seeds.push("git/git");
                seeds.push("redis/redis");
            }
            "csharp" | "c#" => {
                seeds.push("dotnet/runtime");
                seeds.push("dotnet/aspnetcore");
                seeds.push("Unity-Technologies/UnityCsReference");
            }
            "javascript" | "js" => {
                seeds.push("facebook/react");
                seeds.push("vuejs/vue");
                seeds.push("expressjs/express");
                seeds.push("nodejs/node");
            }
            "typescript" | "ts" => {
                seeds.push("microsoft/TypeScript");
                seeds.push("angular/angular");
                seeds.push("nestjs/nest");
            }
            "kotlin" => {
                seeds.push("JetBrains/kotlin");
                seeds.push("square/okhttp");
                seeds.push("Kotlin/kotlinx.coroutines");
            }
            "swift" => {
                seeds.push("apple/swift");
                seeds.push("Alamofire/Alamofire");
                seeds.push("vapor/vapor");
            }
            "ruby" => {
                seeds.push("rails/rails");
                seeds.push("Homebrew/brew");
            }
            "php" => {
                seeds.push("laravel/laravel");
                seeds.push("symfony/symfony");
                seeds.push("WordPress/WordPress");
            }
            "scala" => {
                seeds.push("scala/scala");
                seeds.push("akka/akka");
                seeds.push("apache/spark");
            }
            "shell" | "bash" => {
                seeds.push("ohmyzsh/ohmyzsh");
                seeds.push("nvm-sh/nvm");
            }
            _ => {}
        }
    }

    seeds
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_get_seed_repos() {
        let seeds = get_seed_repos(&["java".to_string()]);
        assert!(seeds.contains(&"spring-projects/spring-boot"));
        assert!(!seeds.contains(&"tokio-rs/tokio"));

        let seeds_multi = get_seed_repos(&["rust".to_string(), "go".to_string()]);
        assert!(seeds_multi.contains(&"tokio-rs/tokio"));
        assert!(seeds_multi.contains(&"golang/go"));

        let seeds_empty = get_seed_repos(&["unknown_lang".to_string()]);
        assert!(seeds_empty.is_empty());
    }
}
