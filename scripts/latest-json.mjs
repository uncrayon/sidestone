// Writes latest.json: which version is the newest, what it brings, and the package for each computer.
// Every app looks at this file beside the newest release (src-tauri/src/update.rs).
//   node scripts/latest-json.mjs <folder with the packages and their .sig files> <text of the release>
// A package with a signature goes under "platforms", from where the app can install it. Each signature is
// checked here first, with the key that is inside the app. The .sig files are deleted: they are in the file.
import { createHash, createPublicKey, verify } from "node:crypto";
import { existsSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const [folder, text] = process.argv.slice(2);
const { version } = JSON.parse(readFileSync(join(root, "package.json"), "utf8"));
const { pubkey } = JSON.parse(readFileSync(join(root, "src-tauri/tauri.conf.json"), "utf8")).plugins.updater;
const key = process.env.SIDESTONE_PUBKEY ?? pubkey;
const releases = "https://github.com/uncrayon/sidestone/releases";
const stop = (why) => { console.error(`::error::${why}`); process.exit(1); };

// What update.rs calls this computer, the package a person takes, and the one the updater puts in place.
// A .deb and a .rpm are installed by the person, so they have no signature.
const TABLE = [
  ["darwin-aarch64-app", `Sidestone_${version}_aarch64.dmg`, `Sidestone_${version}_aarch64.app.tar.gz`],
  ["darwin-x86_64-app", `Sidestone_${version}_x64.dmg`, `Sidestone_${version}_x64.app.tar.gz`],
  ["windows-x86_64-nsis", `Sidestone_${version}_x64-setup.exe`, `Sidestone_${version}_x64-setup.exe`],
  ["windows-x86_64-msi", `Sidestone_${version}_x64_en-US.msi`, `Sidestone_${version}_x64_en-US.msi`],
  ["linux-x86_64-appimage", `Sidestone_${version}_amd64.AppImage`, `Sidestone_${version}_amd64.AppImage`],
  ["linux-aarch64-appimage", `Sidestone_${version}_aarch64.AppImage`, `Sidestone_${version}_aarch64.AppImage`],
  ["linux-x86_64-deb", `Sidestone_${version}_amd64.deb`],
  ["linux-aarch64-deb", `Sidestone_${version}_arm64.deb`],
  ["linux-x86_64-rpm", `Sidestone-${version}-1.x86_64.rpm`],
  ["linux-aarch64-rpm", `Sidestone-${version}-1.aarch64.rpm`],
];

/** A signature of minisign: algorithm, key id and signature, then a comment that is signed as well. */
function check(file, sig) {
  const lines = (b64) => Buffer.from(b64, "base64").toString("utf8").split("\n");
  const pub = Buffer.from(lines(key)[1], "base64");
  const [, main, comment, whole] = lines(sig);
  const signed = Buffer.from(main, "base64");
  if (signed.subarray(0, 2).toString() !== "ED") return "it is of an unknown kind";
  if (!signed.subarray(2, 10).equals(pub.subarray(2, 10))) return "it was made with another key than the one inside the app";
  const ed = createPublicKey({ key: Buffer.concat([Buffer.from("302a300506032b6570032100", "hex"), pub.subarray(10)]), format: "der", type: "spki" });
  const said = comment.replace("trusted comment: ", "");
  if (!verify(null, createHash("blake2b512").update(readFileSync(file)).digest(), ed, signed.subarray(10))) return "it does not fit the file";
  if (!verify(null, Buffer.concat([signed.subarray(10), Buffer.from(said)]), ed, Buffer.from(whole, "base64"))) return "its comment was changed";
  if (!said.split("\t").includes(`version:${version}`)) return `it is not for version ${version}`;
}

const platforms = {}, files = {};
for (const [name, person, updater] of TABLE) {
  if (!existsSync(join(folder, person))) stop(`${person} is missing.`);
  files[name] = { name: person, bytes: statSync(join(folder, person)).size };
  if (!key || !updater) continue;
  const at = join(folder, updater);
  if (!existsSync(at) || !existsSync(`${at}.sig`)) stop(`${updater} or its signature is missing.`);
  const signature = readFileSync(`${at}.sig`, "utf8").trim();
  const wrong = check(at, signature);
  if (wrong) stop(`The signature of ${updater} is not good: ${wrong}.`);
  platforms[name] = { url: `${releases}/download/v${version}/${updater}`, signature };
}
if (!key) console.log("::warning::There is no key in tauri.conf.json, so this version can only be installed by hand. See README, Releases.");
for (const f of readdirSync(folder)) if (f.endsWith(".sig")) rmSync(join(folder, f));
writeFileSync(join(folder, "latest.json"), JSON.stringify({ version, notes: readFileSync(text, "utf8"), pub_date: new Date().toISOString(), platforms, files }, null, 1));
console.log(`latest.json: version ${version}, ${Object.keys(files).length} packages, ${Object.keys(platforms).length} of them signed.`);
