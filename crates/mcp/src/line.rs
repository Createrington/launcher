use std::path::Path;

/// The argument that makes the launcher's program serve an AI client in place of opening the launcher.
pub const ARGUMENT: &str = "--mcp";

/// The command an AI client is configured with to start `program` as its tool provider, as one line.
pub fn line_of(program: &Path) -> String {
    let program = program.to_string_lossy();
    // A path with a space is two words to whatever reads the line, and no path on Windows holds a quote.
    if program.contains(' ') {
        format!("\"{program}\" {ARGUMENT}")
    } else {
        format!("{program} {ARGUMENT}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_in_a_folder_with_a_space_is_quoted() {
        assert_eq!(
            line_of(Path::new(r"C:\Program Files\Createrington\launcher.exe")),
            r#""C:\Program Files\Createrington\launcher.exe" --mcp"#
        );
        assert_eq!(
            line_of(Path::new("/usr/bin/createrington-launcher")),
            "/usr/bin/createrington-launcher --mcp"
        );
    }
}
