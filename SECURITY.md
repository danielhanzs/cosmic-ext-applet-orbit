# Security Policy

## Supported Versions

Security fixes are provided for the latest release on `main` (`2.2.x`).

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for security vulnerabilities.

Instead, report vulnerabilities privately through GitHub Security Advisories:

- https://github.com/danielhanzs/cosmic-ext-applet-orbit/security/advisories/new

Please include a clear description of the issue, steps to reproduce, and any affected components.

## Security Scope

Orbit interacts with desktop and system services and pays particular attention to:

- **NetworkManager Secret Agent:** verifies that callers requesting secrets are the bus owner of `org.freedesktop.NetworkManager`.
- **Host Command & Script Execution:** custom tiles and script cards execute user-configured commands via `sh -c` on the host; imported configuration files list all commands for explicit review before saving.
- **Flatpak Isolation:** user-defined tiles and script cards are stored in Orbit's private config directory rather than shared desktop config directories.
