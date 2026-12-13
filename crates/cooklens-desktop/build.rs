use std::env;

const REPOSITORY_VARIABLES: &[&str] = &["COOKLENS_GITHUB_REPOSITORY"];

fn main() {
    for variable in REPOSITORY_VARIABLES {
        println!("cargo:rerun-if-env-changed={variable}");
        if let Ok(value) = env::var(variable) {
            if is_valid_repository(&value) {
                println!("cargo:rustc-env={variable}={}", value.trim());
            } else if !value.trim().is_empty() {
                println!("cargo:warning=Ignoring invalid {variable} repository coordinate");
            }
        }
    }
}

fn is_valid_repository(repository: &str) -> bool {
    let mut parts = repository.trim().split('/');
    let Some(owner) = parts.next() else {
        return false;
    };
    let Some(repo) = parts.next() else {
        return false;
    };
    parts.next().is_none() && is_valid_component(owner) && is_valid_component(repo)
}

fn is_valid_component(component: &str) -> bool {
    !component.is_empty()
        && component != "."
        && component != ".."
        && component
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}
