#!/usr/bin/env node

import { createHash } from "node:crypto";
import { readFile, readdir, writeFile } from "node:fs/promises";
import path from "node:path";

const DEFAULT_NOTES =
  "See CHANGELOG.md for release notes. macOS and Windows builds are not commercially code-signed yet; read the installation warning in README before running them.";

function parseArgs(argv) {
  const options = {};

  for (let index = 0; index < argv.length; index += 2) {
    const name = argv[index];
    const value = argv[index + 1];

    if (!name?.startsWith("--") || value === undefined) {
      throw new Error(`Invalid argument near ${name ?? "<end>"}.`);
    }

    options[name.slice(2)] = value;
  }

  return options;
}

function requireSingleFile(files, predicate, description) {
  const matches = files.filter(predicate);

  if (matches.length !== 1) {
    throw new Error(
      `Expected exactly one ${description}, found ${matches.length}: ${matches.join(", ") || "none"}.`,
    );
  }

  return matches[0];
}

function releaseAssetUrl(repository, tag, filename) {
  return `https://github.com/${repository}/releases/download/${encodeURIComponent(tag)}/${encodeURIComponent(filename)}`;
}

async function readSignature(assetsDir, files, artifact) {
  const signatureName = `${artifact}.sig`;

  if (!files.includes(signatureName)) {
    throw new Error(`Missing updater signature ${signatureName}.`);
  }

  const signature = (await readFile(path.join(assetsDir, signatureName), "utf8")).trim();

  if (!signature) {
    throw new Error(`Updater signature ${signatureName} is empty.`);
  }

  if (!/^[A-Za-z0-9+/]+={0,2}$/.test(signature) || signature.length % 4 !== 0) {
    throw new Error(`Updater signature ${signatureName} is not valid Base64.`);
  }

  const decoded = Buffer.from(signature, "base64").toString("utf8");

  if (
    !/(?:^|\n)untrusted comment:/.test(decoded) ||
    !/(?:^|\n)trusted comment:/.test(decoded)
  ) {
    throw new Error(`Updater signature ${signatureName} is not a minisign signature.`);
  }

  return signature;
}

async function sha256(filePath) {
  return createHash("sha256").update(await readFile(filePath)).digest("hex");
}

async function main() {
  const options = parseArgs(process.argv.slice(2));
  const assetsDir = path.resolve(options["assets-dir"] ?? "release-assets");
  const repository = options.repository ?? process.env.GITHUB_REPOSITORY;
  const tag = options.tag ?? process.env.GITHUB_REF_NAME;
  const notes = options.notes ?? process.env.RELEASE_NOTES ?? DEFAULT_NOTES;
  const pubDate = options["pub-date"] ?? new Date().toISOString();

  if (!repository || !/^[^/\s]+\/[^/\s]+$/.test(repository)) {
    throw new Error("A repository in owner/name form is required.");
  }

  if (!tag || !/^v\d+\.\d+\.\d+(?:[-+].+)?$/.test(tag)) {
    throw new Error("A version tag such as v0.1.0 is required.");
  }

  if (Number.isNaN(Date.parse(pubDate))) {
    throw new Error(`Invalid publication date ${pubDate}.`);
  }

  const version = tag.slice(1);
  const packageJson = JSON.parse(await readFile(path.resolve("package.json"), "utf8"));
  const tauriConfig = JSON.parse(
    await readFile(path.resolve("src-tauri/tauri.conf.json"), "utf8"),
  );

  if (packageJson.version !== version || tauriConfig.version !== version) {
    throw new Error(
      `Tag version ${version} does not match package.json (${packageJson.version}) and Tauri (${tauriConfig.version}) versions.`,
    );
  }

  const entries = await readdir(assetsDir, { withFileTypes: true });
  const files = entries.filter((entry) => entry.isFile()).map((entry) => entry.name);

  if (files.some((filename) => /[\r\n]/.test(filename))) {
    throw new Error("Release asset filenames must not contain line breaks.");
  }

  const macArchive = requireSingleFile(
    files,
    (filename) => /\.app\.tar\.gz$/i.test(filename),
    "macOS updater archive",
  );
  const macDmg = requireSingleFile(
    files,
    (filename) => /\.dmg$/i.test(filename),
    "macOS installer DMG",
  );
  const windowsInstaller = requireSingleFile(
    files,
    (filename) => /(?:x64|x86_64)-setup\.exe$/i.test(filename),
    "Windows NSIS updater installer",
  );

  if (!/_universal\.app\.tar\.gz$/i.test(macArchive)) {
    throw new Error(`Expected a Universal macOS updater archive, found ${macArchive}.`);
  }

  if (!/_universal\.dmg$/i.test(macDmg)) {
    throw new Error(`Expected a Universal macOS DMG, found ${macDmg}.`);
  }

  const macSignature = await readSignature(assetsDir, files, macArchive);
  const windowsSignature = await readSignature(assetsDir, files, windowsInstaller);
  const macPlatform = {
    signature: macSignature,
    url: releaseAssetUrl(repository, tag, macArchive),
  };
  const windowsPlatform = {
    signature: windowsSignature,
    url: releaseAssetUrl(repository, tag, windowsInstaller),
  };
  const latest = {
    version,
    notes,
    pub_date: new Date(pubDate).toISOString(),
    platforms: {
      "darwin-aarch64": macPlatform,
      "darwin-aarch64-app": macPlatform,
      "darwin-x86_64": macPlatform,
      "darwin-x86_64-app": macPlatform,
      "windows-x86_64": windowsPlatform,
      "windows-x86_64-nsis": windowsPlatform,
    },
  };

  await writeFile(
    path.join(assetsDir, "latest.json"),
    `${JSON.stringify(latest, null, 2)}\n`,
  );

  const checksumEntries = (await readdir(assetsDir, { withFileTypes: true }))
    .filter((entry) => entry.isFile() && entry.name !== "SHA256SUMS.txt")
    .map((entry) => entry.name)
    .sort((left, right) => left.localeCompare(right, "en"));
  const checksums = [];

  for (const filename of checksumEntries) {
    checksums.push(`${await sha256(path.join(assetsDir, filename))}  ${filename}`);
  }

  await writeFile(path.join(assetsDir, "SHA256SUMS.txt"), `${checksums.join("\n")}\n`);

  console.log(
    `Generated latest.json and SHA256SUMS.txt for ${tag} from ${macArchive} and ${windowsInstaller}.`,
  );
}

main().catch((error) => {
  console.error(error instanceof Error ? error.message : error);
  process.exitCode = 1;
});
