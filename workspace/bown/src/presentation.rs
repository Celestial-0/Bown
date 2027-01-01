use anyhow::Context;
use bown::{InitReceipt, IntegrityReport, PackageReceipt, VerificationReport};
use std::io::{self, Write};
use std::process::ExitCode;

pub(crate) fn exit_status(result: anyhow::Result<()>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let mut diagnostics = io::stderr().lock();
            // Preserve the exit code even if stderr is closed.
            let _ = writeln!(diagnostics, "error: {error:#}").and_then(|()| diagnostics.flush());
            ExitCode::from(2)
        }
    }
}

pub(crate) fn arguments(error: &clap::Error) -> ExitCode {
    let delivered = error
        .print()
        .and_then(|()| {
            if error.use_stderr() {
                io::stderr().lock().flush()
            } else {
                io::stdout().lock().flush()
            }
        })
        .context("could not write command-line output");
    match delivered {
        Err(error) => exit_status(Err(error)),
        Ok(()) if error.use_stderr() => ExitCode::from(2),
        Ok(()) => ExitCode::SUCCESS,
    }
}

pub(crate) fn initialized(receipt: &InitReceipt) -> anyhow::Result<()> {
    render_initialized(receipt, &mut io::stdout().lock(), &mut io::stderr().lock())
}

fn render_initialized(
    receipt: &InitReceipt,
    output: &mut impl Write,
    diagnostics: &mut impl Write,
) -> anyhow::Result<()> {
    writeln!(
        output,
        "Initialized release configuration for {} {}:\n  {}",
        receipt.application_name,
        receipt.application_version,
        receipt.config_path.display()
    )
    .and_then(|()| output.flush())
    .with_context(|| {
        format!(
            "configuration was created at {}, but its success message could not be written; no need to retry initialization",
            receipt.config_path.display()
        )
    })?;
    if let Some(warning) = &receipt.cleanup_warning {
        writeln!(
            diagnostics,
            "warning: configuration was created at {}; {warning}. No need to retry initialization. Remove only the named temporary location after confirming no operation is using it.",
            receipt.config_path.display()
        )
        .and_then(|()| diagnostics.flush())
        .with_context(|| {
            format!(
                "configuration was created at {}, but its cleanup warning could not be written; no need to retry initialization; {warning}",
                receipt.config_path.display()
            )
        })?;
    }
    Ok(())
}

pub(crate) fn packaged(receipt: &PackageReceipt) -> anyhow::Result<()> {
    render_packaged(receipt, &mut io::stdout().lock())
}

fn render_packaged(receipt: &PackageReceipt, output: &mut impl Write) -> anyhow::Result<()> {
    writeln!(
        output,
        "Packaged {} {} for {} as an unsigned ZIP candidate:\n  {}\n  {}",
        receipt.application_name,
        receipt.application_version,
        receipt.target,
        receipt.archive_path.display(),
        receipt.inventory_path.display(),
    )
    .and_then(|()| output.flush())
    .with_context(|| {
        format!(
            "candidate was created at {} and {}, but its success message could not be written",
            receipt.archive_path.display(),
            receipt.inventory_path.display()
        )
    })
}

pub(crate) fn verified_with_options(report: &VerificationReport) -> anyhow::Result<()> {
    if let Some(imports) = &report.imports {
        render_imports(imports, &mut io::stderr().lock())
            .context("cannot write the import advisory")?;
    }
    render_verified(
        &report.integrity,
        report
            .publisher
            .as_ref()
            .map(|publisher| publisher.principal.as_str()),
        report.layout.as_ref().map(|layout| layout.files_checked),
        &mut io::stdout().lock(),
    )
}

fn render_imports(report: &bown::ImportReport, output: &mut impl Write) -> io::Result<()> {
    use bown::{ImportLocation, ImportReport};
    const DISPLAY_LIMIT: usize = 16;
    match report {
        ImportReport::Absent => writeln!(output, "No static import directory.")?,
        ImportReport::Complete(items) => {
            writeln!(
                output,
                "Static imports: {} unique names. Windows can supply system DLLs.",
                items.len()
            )?;
            for item in items.iter().take(DISPLAY_LIMIT) {
                let (prefix, message) = match item.location {
                    ImportLocation::BesideExecutable => ("", "beside the executable"),
                    ImportLocation::Elsewhere => ("warning: ", "elsewhere in the archive"),
                    ImportLocation::Missing => ("warning: ", "missing from the archive"),
                    ImportLocation::ApiSet => ("", "API set contract"),
                    _ => ("", "unknown location"),
                };
                writeln!(output, "{prefix}{}: {message}", item.name)?;
            }
            if items.len() > DISPLAY_LIMIT {
                let omitted = &items[DISPLAY_LIMIT..];
                let mut missing = 0;
                let mut elsewhere = 0;
                for item in omitted {
                    match item.location {
                        ImportLocation::Missing => missing += 1,
                        ImportLocation::Elsewhere => elsewhere += 1,
                        _ => {}
                    }
                }
                writeln!(output, "{} additional import names omitted.", omitted.len())?;
                if missing + elsewhere > 0 {
                    writeln!(
                        output,
                        "warning: {missing} missing, {elsewhere} elsewhere in the archive among omitted imports."
                    )?;
                }
            }
        }
        ImportReport::Incomplete => writeln!(
            output,
            "warning: static import scan incomplete (malformed or unsupported PE image)"
        )?,
        _ => writeln!(output, "Static import scan unavailable for this target.")?,
    }
    output.flush()
}

fn render_verified(
    report: &IntegrityReport,
    principal: Option<&str>,
    files_checked: Option<usize>,
    output: &mut impl Write,
) -> anyhow::Result<()> {
    let layout = files_checked.map_or_else(String::new, |count| {
        let suffix = if count == 1 { "" } else { "s" };
        format!(" Checked {count} independent layout assertion{suffix}.")
    });
    let publisher = match principal {
        Some(name) => format!("Authenticated publisher {name} under the supplied policy;"),
        None => "This does not establish who published it;".to_owned(),
    };
    writeln!(
        output,
        "Verification succeeded: recorded integrity matches the supplied inventory for {}.{layout} {publisher} this check does not establish runtime portability, installability, or safety to execute.",
        report.archive_filename
    )
    .and_then(|()| output.flush())
    .with_context(|| {
        format!(
            "verification succeeded for {}, but its success message could not be written",
            report.archive_filename
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::{self, Write};

    fn write_test_input(path: &std::path::Path) {
        #[cfg(windows)]
        fs::copy(std::env::current_exe().unwrap(), path).unwrap();
        #[cfg(not(windows))]
        fs::write(path, crate::test_pe::executable()).unwrap();
    }

    struct ClosedOutput;

    impl Write for ClosedOutput {
        fn write(&mut self, _bytes: &[u8]) -> io::Result<usize> {
            Err(io::Error::new(io::ErrorKind::BrokenPipe, "closed terminal"))
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    struct FlushFailure;

    impl Write for FlushFailure {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "closed terminal on flush",
            ))
        }
    }

    #[test]
    fn initialized_cleanup_warning_keeps_normal_stdout_and_success_status() {
        let receipt = InitReceipt {
            application_name: "Committed app".into(),
            application_version: "1.2.3".into(),
            config_path: r"C:\prepared\release.toml".into(),
            cleanup_warning: Some(bown::CleanupFailure {
                action: "remove staging directory",
                path: r"C:\prepared\.bown-stage-held".into(),
                cause: io::Error::from_raw_os_error(32),
            }),
        };
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let result = render_initialized(&receipt, &mut stdout, &mut stderr);
        assert_eq!(exit_status(result), std::process::ExitCode::SUCCESS);
        assert_eq!(
            String::from_utf8(stdout).unwrap(),
            "Initialized release configuration for Committed app 1.2.3:\n  C:\\prepared\\release.toml\n"
        );
        let warning = String::from_utf8(stderr).unwrap();
        for expected in [
            "warning:",
            "configuration was created",
            r"C:\prepared\release.toml",
            "remove staging directory",
            r"C:\prepared\.bown-stage-held",
            "temporary material may remain",
            "No need to retry",
            &receipt.cleanup_warning.as_ref().unwrap().cause.to_string(),
        ] {
            assert!(warning.contains(expected), "{warning}");
        }
    }

    #[test]
    fn initialization_presentation_failures_preserve_committed_configuration() {
        let area = tempfile::tempdir().unwrap();
        write_test_input(&area.path().join("app.exe"));
        let mut receipt = bown::initialize(bown::InitOptions {
            config_path: area.path().join("release.toml"),
            name: "Committed app".into(),
            app_version: "1.2.3".into(),
            executable: "app.exe".into(),
            destination: None,
            target: "x86_64-pc-windows-msvc".into(),
        })
        .unwrap();
        assert!(receipt.cleanup_warning.is_none());
        let config = receipt.config_path.clone();
        let bytes = fs::read(&config).unwrap();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        render_initialized(&receipt, &mut stdout, &mut stderr).unwrap();
        assert!(stderr.is_empty());
        receipt.cleanup_warning = Some(bown::CleanupFailure {
            action: "remove staging directory",
            path: area.path().join(".bown-stage-held"),
            cause: io::Error::from_raw_os_error(32),
        });
        for (result, warning_failed) in [
            (
                render_initialized(&receipt, &mut ClosedOutput, &mut stderr),
                false,
            ),
            (
                render_initialized(&receipt, &mut FlushFailure, &mut stderr),
                false,
            ),
            (
                render_initialized(&receipt, &mut stdout, &mut ClosedOutput),
                true,
            ),
            (
                render_initialized(&receipt, &mut stdout, &mut FlushFailure),
                true,
            ),
        ] {
            let error = result.unwrap_err();
            assert_eq!(
                error.downcast_ref::<io::Error>().unwrap().kind(),
                io::ErrorKind::BrokenPipe
            );
            let message = format!("{error:#}");
            assert!(message.contains("configuration was created"), "{message}");
            assert!(message.contains(&config.display().to_string()), "{message}");
            assert!(message.contains("no need to retry"), "{message}");
            if warning_failed {
                let warning = receipt.cleanup_warning.as_ref().unwrap();
                for expected in [
                    "cleanup warning could not be written",
                    warning.action,
                    &warning.path.display().to_string(),
                    &warning.cause.to_string(),
                ] {
                    assert!(message.contains(expected), "{message}");
                }
            }
            assert_eq!(fs::read(&config).unwrap(), bytes);
        }
        drop(receipt);
        assert_eq!(fs::read(config).unwrap(), bytes);
    }

    #[test]
    fn package_presentation_failure_preserves_committed_candidate() {
        let area = tempfile::tempdir().unwrap();
        let input = area.path().join("input");
        fs::create_dir(&input).unwrap();
        write_test_input(&input.join("Input.exe"));
        let config = input.join("release.toml");
        bown::initialize(bown::InitOptions {
            config_path: config.clone(),
            name: "Terminal test".into(),
            app_version: "1.2.3".into(),
            executable: "Input.exe".into(),
            destination: None,
            target: "x86_64-pc-windows-msvc".into(),
        })
        .unwrap();
        let output = area.path().join(".").join("candidate");
        let receipt = bown::package(&config, &output).unwrap();
        let archive = fs::read(&receipt.archive_path).unwrap();
        let inventory = fs::read(&receipt.inventory_path).unwrap();
        for result in [
            render_packaged(&receipt, &mut ClosedOutput),
            render_packaged(&receipt, &mut FlushFailure),
        ] {
            let error = result.unwrap_err();
            assert_eq!(
                error.downcast_ref::<io::Error>().unwrap().kind(),
                io::ErrorKind::BrokenPipe
            );
            let message = format!("{error:#}");
            assert!(message.contains("candidate was created"), "{message}");
            for path in [&receipt.archive_path, &receipt.inventory_path] {
                assert!(message.contains(&path.display().to_string()), "{message}");
            }
        }
        drop(receipt);
        assert_eq!(fs::read(output.join("candidate.zip")).unwrap(), archive);
        assert_eq!(fs::read(output.join("inventory.json")).unwrap(), inventory);
        assert!(bown::verify(&output.join("inventory.json")).is_ok());
    }

    #[test]
    fn verification_presentation_reports_success_or_preserves_delivery_failure_cause() {
        let report = IntegrityReport {
            archive_filename: "candidate.zip".into(),
            archive_size_bytes: 123,
            payload_count: 1,
        };
        let mut stdout = Vec::new();
        render_verified(&report, None, None, &mut stdout).unwrap();
        assert_eq!(
            String::from_utf8(stdout).unwrap(),
            "Verification succeeded: recorded integrity matches the supplied inventory for candidate.zip. This does not establish who published it; this check does not establish runtime portability, installability, or safety to execute.\n"
        );
        for result in [
            render_verified(&report, None, None, &mut ClosedOutput),
            render_verified(&report, None, Some(2), &mut FlushFailure),
        ] {
            let error = result.unwrap_err();
            assert_eq!(
                error.downcast_ref::<io::Error>().unwrap().kind(),
                io::ErrorKind::BrokenPipe
            );
            let message = format!("{error:#}");
            assert!(message.contains("verification succeeded"), "{message}");
            assert!(message.contains("candidate.zip"), "{message}");
            assert!(message.contains("could not be written"), "{message}");
        }
    }
}
