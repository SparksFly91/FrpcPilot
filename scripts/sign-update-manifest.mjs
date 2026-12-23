import { createHash, createPrivateKey, createPublicKey, sign } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const [tag, assetsDir, notesPath, outputPath] = process.argv.slice(2);
const stableTag = /^v(?:[2-9]|[1-9][0-9]+)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)$/;
if (!stableTag.test(tag) || !assetsDir || !notesPath || !outputPath) {
  throw new Error('Usage: sign-update-manifest.mjs vMAJOR.MINOR.PATCH ASSETS_DIR NOTES OUTPUT');
}

const privateKey = createPrivateKey(process.env.FRPCPILOT_UPDATE_SIGNING_KEY ?? '');
const publicKey = createPublicKey(privateKey).export({ format: 'jwk' });
if (publicKey.crv !== 'Ed25519' || publicKey.x !== process.env.FRPCPILOT_UPDATE_PUBLIC_KEY) {
  throw new Error('The signing key must match FRPCPILOT_UPDATE_PUBLIC_KEY');
}

const packages = {};
for (const name of ['FrpcPilot-windows-x64.zip', 'FrpcPilot-macos-arm64.dmg', 'FrpcPilot-linux-x64.tar.gz']) {
  const bytes = readFileSync(join(assetsDir, name));
  if (bytes.length === 0 || bytes.length > 256 * 1024 * 1024) {
    throw new Error(`Invalid update package size for ${name}`);
  }
  packages[name] = { size: bytes.length, sha256: createHash('sha256').update(bytes).digest('hex') };
}

const payload = JSON.stringify({
  schema: 1,
  channel: 'frpcpilot-gpui-stable',
  version: tag.slice(1),
  notes: readFileSync(notesPath, 'utf8'),
  packages,
});
const signature = sign(null, Buffer.from(payload, 'utf8'), privateKey).toString('base64');
const envelope = JSON.stringify({ payload, signature }) + '\n';
if (Buffer.byteLength(envelope) > 2 * 1024 * 1024) {
  throw new Error('Update manifest is too large');
}
writeFileSync(outputPath, envelope);
