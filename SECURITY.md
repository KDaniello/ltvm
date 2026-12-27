# Security policy

## Reporting a vulnerability

Report a vulnerability in private: open the **Security** tab of this repository and choose **Report a vulnerability**.
Do not open a public issue for it.

Include:

- the commit you tested
- the `.boc` file or the text of IR that shows the problem
- the command or the code that you ran
- the result and its impact

Do not include private keys or seed phrases.

## Scope

LTVM reads contracts written by strangers, so its input is untrusted. These problems are vulnerabilities:

- `optimize` or `emit` produces code that behaves differently from its input
- a contract or a text of IR makes LTVM panic, hang or use memory without limit
- the lifter shows code that the contract does not run, or hides code that it runs

Report other bugs as [issues](https://github.com/KDaniello/ltvm/issues).

A vulnerability in TVM or in a TON contract belongs to its own project. For TON, see
[ton-blockchain/bug-bounty](https://github.com/ton-blockchain/bug-bounty).

## Supported versions

Fixes go to the `main` branch. LTVM has no releases yet.

## Disclosure

Please keep the report private until a fix is in `main`.
