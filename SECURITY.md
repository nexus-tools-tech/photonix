# Security

## Reporting

Report vulnerabilities privately via **security@nexustools.tech** or GitHub **Private Vulnerability Reporting** (Security -> Advisories -> Report a vulnerability) instead of opening public issues. We aim to acknowledge reports within 48 hours.

## Secrets

- Never commit `.env`, signing private keys (`*.key`), or API credentials.
- Use `.env.example` as a template only.
- Git hooks under `.githooks/` block secret files on commit (`pre-commit`) and run open-source leak/version checks before push (`pre-push`). Enable once with `scripts/setup-git-hooks.ps1`.

## Local Credentials (BYOK)

- In open-source builds, user-supplied AI API keys are stored strictly locally via OS configuration / keychain paths and never transmitted to third-party servers other than the AI provider configured by the user.
- Telemetry and crash uploading are disabled in open-source builds.

## Updates

- Signed binary distributions and managed update verification are handled by official release pipelines outside the open-source repository.
