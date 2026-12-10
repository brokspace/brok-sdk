# Publishing the SDK packages

For the maintainer. Nothing publishes these packages by itself: [`publish-sdks.yml`](../.github/workflows/publish-sdks.yml)
is only started by hand, and does nothing until the steps below are done for a package. The crate is released as
before, and none of its workflows touches `sdks/`.

## Status

| Registry | State (2026-12-10) |
|---|---|
| npm | **Done for 0.1.0**: `@brokspace/sdk` is published (the tarball matches `sdks/typescript`; no provenance, because the first version was published from a machine). Later versions go through the workflow |
| PyPI | Pending: `brok-sdk` is not on PyPI yet |
| Maven Central | Pending: `org.brokspace:brok-sdk` is not on Maven Central yet |

## Names

Read-only lookups on 2026-12-08 (npm: published since 2026-12-10, see Status):

| Registry | Name | Found | A lookup cannot tell | If it is refused |
|---|---|---|---|---|
| npm | `@brokspace/sdk` | no package, and no package under the `@brokspace` scope | whether the organization or user name `brokspace` is free: one without packages looks the same | `brok-sdk` (no package either) |
| PyPI | `brok-sdk` | no project (also none at `broksdk` or `brokspace-sdk`) | whether PyPI accepts it: reserved and too similar names are refused only when used | `brokspace-sdk` (no project either) |
| Maven Central | `org.brokspace:brok-sdk` | nothing under `org.brokspace`; `brokspace.org` is registered and resolves | whether the namespace is already claimed without a release | `io.github.brokspace` (nothing there either) |

Nothing reserves a name until the first publish.

## Once, on GitHub

1. Settings, Environments: create `npm`, `pypi` and `maven-central`. For each, add yourself as a required reviewer
   and limit deployments to the `main` branch.
2. Each package is enabled by its own repository variable, set when its registry is ready (see below).
3. The SDKs must be on `main` (the promotion from `staging` does that).

## Before the first publish of a package

Each README ships with its package. In a pull request, remove the "Not published yet" notice from the package's
README and update the status table in [README.md](README.md) and the one above. (Done for TypeScript.)

## npm

Steps 1 to 3 and 5 are done (`PUBLISH_NPM` is set); `@brokspace/sdk` 0.1.0 is on npm. Keep step 4 (trusted publisher) and
step 6 for the next version.

1. Create an account on npmjs.com and turn on two-factor authentication.
2. Create the organization `brokspace` (profile picture, "Add Organization", the free plan for public packages).
   If the name is taken, rename the package to `brok-sdk` in `typescript/package.json`, the lock file and the
   README.
3. Publish the first version from your machine: npm accepts a trusted publisher only for a package that exists.
   With Node 24 and a clean copy of `main`:

   ```sh
   cd sdks/typescript
   npm ci && npm run build && npm test
   npm login
   npm publish --access public
   ```

4. When the next version is ready (npm drops a publisher that does not publish within 2 days): package settings,
   "Trusted Publisher", GitHub Actions, with organization `brokspace`, repository `brok-sdk`, workflow
   `publish-sdks.yml` and environment `npm`. Leave only the default action, `npm stage publish`.
5. Set the repository variable: `gh variable set PUBLISH_NPM -b true -R brokspace/brok-sdk`.
6. For each later version: `gh workflow run publish-sdks.yml --ref main -f sdk=typescript`, then approve the staged
   version on npmjs.com ("Staged Packages", with 2FA).

## PyPI

1. Create an account on pypi.org and turn on two-factor authentication.
2. Account sidebar, "Publishing", add a pending publisher (GitHub): PyPI project name `brok-sdk`, owner `brokspace`,
   repository `brok-sdk`, workflow `publish-sdks.yml`, environment `pypi`. No token is needed. If PyPI refuses the
   name, use `brokspace-sdk` there and in `python/pyproject.toml` (the import stays `brok_sdk`).
3. `gh variable set PUBLISH_PYPI -b true -R brokspace/brok-sdk`
4. `gh workflow run publish-sdks.yml --ref main -f sdk=python`, then approve the deployment in the run.

## Maven Central

1. Create an account on [central.sonatype.com](https://central.sonatype.com).
2. "View Namespaces", "Add Namespace" `org.brokspace`. Copy the verification key into a TXT record of
   `brokspace.org`, wait for DNS, then "Verify Namespace". (For `io.github.brokspace` instead, write to Central
   Support: an organization namespace is not given automatically. Then change the `groupId`.)
3. Generate a user token (account menu, "Generate User Token") and store it:

   ```sh
   gh secret set MAVEN_CENTRAL_USERNAME -R brokspace/brok-sdk --env maven-central
   gh secret set MAVEN_CENTRAL_PASSWORD -R brokspace/brok-sdk --env maven-central
   ```

4. Create a signing key with a passphrase. Its name and address are public: use the project's, not a personal one.

   ```sh
   gpg --quick-generate-key "Brokspace <ADDRESS OF THE PROJECT>" rsa4096 sign 2y
   gpg --keyserver keyserver.ubuntu.com --send-keys KEY_ID
   gpg --armor --export-secret-keys KEY_ID | gh secret set MAVEN_GPG_PRIVATE_KEY -R brokspace/brok-sdk --env maven-central
   gh secret set MAVEN_GPG_PASSPHRASE -R brokspace/brok-sdk --env maven-central
   ```

   Keep a copy of the key and its revocation certificate somewhere safe.
5. `gh variable set PUBLISH_MAVEN -b true -R brokspace/brok-sdk`
6. `gh workflow run publish-sdks.yml --ref main -f sdk=java`, approve the deployment, then on central.sonatype.com
   open "Deployments", check the validated bundle and press "Publish".

## Later versions

Each package has its own version. Change it in a pull request, with a CHANGELOG entry naming the package:

| Package | Files |
|---|---|
| TypeScript | `npm version X.Y.Z --no-git-tag-version` in `typescript/`, and `SDK_VERSION` in `src/index.ts` |
| Python | `__version__` in `python/src/brok_sdk/__init__.py` |
| Java | `version` and `project.build.outputTimestamp` in `java/pom.xml`, and `SDK_VERSION` in `BrokClient.java` |

Also update the version in the example of that README.

**Commit types:** the crate is released from the Conventional Commits of the whole repository. A change that only
touches `sdks/` must not be `feat` or `fix`, which would release the crate with nothing new in it: use
`chore(sdks)`, `docs(sdks)`, `ci` or `test`.
