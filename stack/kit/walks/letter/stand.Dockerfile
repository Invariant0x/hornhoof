ARG IMAGE
FROM ${IMAGE}
USER 0
COPY --from=pins clients.json /opt/walk/clients.json
# The publisher's file of the pinned version, checked by its sums.
RUN arch=$(dpkg --print-architecture) && node -e 'const { createHash } = require("node:crypto"), fs = require("node:fs"); \
  const pin = JSON.parse(fs.readFileSync("/opt/walk/clients.json"))["claude-" + process.argv[1]]; \
  fetch(pin.url).then(async (r) => { const bytes = Buffer.from(await r.arrayBuffer()); \
    if (createHash("sha256").update(bytes).digest("hex") !== pin.archive_sha256) throw new Error("not the pinned archive"); \
    fs.writeFileSync("/tmp/claude.tgz", bytes); });' "$arch" \
 && tar -xzf /tmp/claude.tgz -C /tmp package/claude && mv /tmp/package/claude /opt/walk/claude \
 && chmod 755 /opt/walk/claude && rm -rf /tmp/claude.tgz /tmp/package
COPY --chmod=755 claude.sh /usr/local/bin/claude
USER 65532:65532
