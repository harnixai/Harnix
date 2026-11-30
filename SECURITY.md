# Security policy

## Reporting a vulnerability

Please do not open a public issue for a security problem. Report it privately through GitHub:
**Security → Report a vulnerability** on <https://github.com/harnixai/Harnix> (GitHub Security Advisories).
The report stays visible only to the maintainers until a fix is out.

Include what you can: the version (`harnix --version`), the mode (1, 2 or 3), what you did, what happened, and what you
expected. A reproduction against the real binary is the most useful thing you can send.

## Supported versions

Only the latest release is supported. Harnix is a developer preview: fixes ship as a new release, not as patches to older ones.

## What counts

Harnix lets an agent run commands and read and write files on your machine, and it runs extension packages in-process or in
a sandboxed process. A report is in scope when it shows one of these boundaries failing:

- a package doing something its consent record does not allow (files, network, environment, storage);
- the mode 3 sandbox letting a process read or write outside its directories;
- a request reaching the backend without the credential its route requires;
- a signature, revocation or expiry check accepting what it should refuse.

Behavior that the documentation says is not a guarantee (see "Safety and disclaimer" in the README) is not a vulnerability by
itself, but a report that the documentation is wrong about it is welcome.

## Our side

We acknowledge a report as soon as a maintainer reads it, tell you whether we consider it in scope, and credit you in the
advisory if you want to be named.
