import { execFileSync } from "node:child_process";

const ALLOWED = new Set([
  "MIT",
  "Apache-2.0",
  "BSD-2-Clause",
  "BSD-3-Clause",
  "ISC",
  "Zlib",
  "Unicode-3.0",
  "MPL-2.0",
  "CC0-1.0",
  "Unlicense",
  "0BSD",
]);

function expressionAllowed(expression) {
  const cleaned = expression.replace(/[()]/g, " ").trim();
  if (cleaned === "") {
    return false;
  }
  return cleaned.split(/\s+OR\s+/i).some((alternative) =>
    alternative.split(/\s+AND\s+/i).every((id) => ALLOWED.has(id.trim())),
  );
}

let raw;
try {
  raw = execFileSync("pnpm", ["-r", "licenses", "list", "--json", "--prod"], {
    encoding: "utf8",
    maxBuffer: 256 * 1024 * 1024,
  });
} catch (error) {
  console.error(`pnpm licenses list failed: ${error.message}`);
  process.exit(2);
}

let report;
try {
  report = JSON.parse(raw);
} catch (error) {
  console.error(`cannot parse pnpm licenses output: ${error.message}`);
  process.exit(2);
}

const violations = [];
for (const [license, packages] of Object.entries(report)) {
  if (expressionAllowed(license)) {
    continue;
  }
  for (const pkg of packages) {
    violations.push(`${pkg.name}@${(pkg.versions ?? []).join(",")}: ${license}`);
  }
}

if (violations.length > 0) {
  console.error("Disallowed npm licenses:");
  for (const line of violations) {
    console.error(`  ${line}`);
  }
  process.exit(1);
}

console.log(`npm licenses ok (${Object.keys(report).length} distinct licenses)`);
