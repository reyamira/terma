import { mkdir, readFile, stat, writeFile } from "node:fs/promises";
import { dirname, relative, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";
import GithubSlugger from "github-slugger";
import type { Nodes, Root } from "mdast";
import remarkGfm from "remark-gfm";
import remarkParse from "remark-parse";
import remarkStringify from "remark-stringify";
import { unified } from "unified";

const site = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const repository = resolve(site, "..");
const destination = resolve(site, "src/routes/docs");
const github = "https://github.com/reyamira/terma";
const rawGithub = "https://raw.githubusercontent.com/reyamira/terma/main";
const markdown = unified().use(remarkParse).use(remarkGfm).use(remarkStringify, {
  fences: true,
  bullet: "-",
  listItemIndent: "one",
  resourceLink: true,
});

const descriptions: Record<string, string> = {
  "install": "Build Terma from source. Preview the planned Cargo and npm packages for the CLI, MCP server, TypeScript tests, and OpenTUI.",
  "sessions": "Read terminal screens, drive persistent sessions, share workspaces, and save evidence.",
  "mcp": "Connect agents to named sessions with MCP tools, events, and background video exports.",
  "semantic-controls": "Find application controls by role and name, send actions, and verify state.",
  "typescript-client": "Test terminal applications with isolated TypeScript sessions, Vitest matchers, and failure evidence.",
  "tape-scripting": "Repeat terminal interactions with readable tape scripts and explicit checks.",
  "rust-library": "Embed terminal rendering, sessions, semantic controls, and event subscriptions in Rust.",
  "driver-protocol": "Build external terminal test clients with the JSON Lines driver protocol.",
  "semantic-protocol": "Expose application controls, snapshots, actions, and events through the semantic socket protocol.",
  "agent-skill": "Teach an agent to read, act, wait, and verify safely through the Terma CLI or MCP.",
};

const readmePages: Record<string, string> = {
  "": "/docs/",
  "install": "/docs/install/#install-the-cli",
  "for-agents": "/agents/",
  "try-a-task": "/docs/#try-a-task",
  "set-up-your-agent": "/docs/#set-up-your-agent",
  "connect-over-mcp": "/docs/#connect-over-mcp",
  "use-the-cli-skill": "/docs/#use-the-cli-skill",
  "mcp-tool-reference": "/docs/#mcp-tool-reference",
  "watch-or-take-over": "/docs/workspaces/",
  "explore-terma": "/docs/#start-with-a-task",
};
const publicFiles: Record<string, string> = {
  "site/theme.py": "/theme.py",
  "docs/screenshots/opencode-haikus.png": "/assets/opencode-haikus.png",
};

// Only these files ship in the portable skill. Preserve frontmatter and relative links.
const references = ["events", "recording", "semantic-controls", "testing", "workspaces"];
const skillFiles = ["SKILL.md", ...references.map(name => `references/${name}.md`)];
const archive: Record<string, string> = {};
for (const file of skillFiles) {
  const source = `skills/terma/${file}`;
  const content = await readFile(resolve(repository, source), "utf8");
  archive[`terma/${file}`] = content;
  await Bun.write(resolve(site, "public", source), content);
  if (file !== "SKILL.md") publicFiles[source] = `/${source}`;
}
await Bun.Archive.write(resolve(site, "public/skills/terma.tar.gz"), archive, { compress: "gzip" });

type Guide = { source: string; slug: string; tree: Root; headings: Set<string> };

function walk(node: Nodes, visit: (node: Nodes) => void): void {
  visit(node);
  if ("children" in node) {
    for (const child of node.children) walk(child, visit);
  }
}

function text(node: Nodes): string {
  if ("children" in node) return node.children.map(text).join("");
  if (node.type === "image" || node.type === "imageReference") return node.alt ?? "";
  if ("value" in node && node.type !== "html") return node.value;
  return "";
}

function headingIds(tree: Root): Set<string> {
  const slugger = new GithubSlugger();
  const headings = new Set<string>();
  walk(tree, (node) => {
    if (node.type === "heading") headings.add(slugger.slug(text(node)));
  });
  return headings;
}

// Only publish the guides selected for the site, never arbitrary repository notes.
const files = Object.keys(descriptions).map(slug => ({
  source: slug === "agent-skill" ? "skills/terma/SKILL.md" : `docs/${slug}.md`,
  slug,
}));

const guides = new Map<string, Guide>();
for (const file of files) {
  const source = (await readFile(resolve(repository, file.source), "utf8"))
    .replace(/^---\r?\n[\s\S]*?\r?\n---(?:\r?\n|$)/, "");
  const tree = markdown.parse(source);
  // The standalone skill uses the product name. Give the website guide its full title.
  if (file.slug === "agent-skill") {
    const heading = tree.children.find(node => node.type === "heading" && node.depth === 1);
    if (heading?.type !== "heading") throw new Error("Agent skill needs a page heading");
    heading.children = [{ type: "text", value: "Terma agent skill" }];
  }
  guides.set(file.source, { ...file, tree, headings: headingIds(tree) });
}

// The skill is the source of the CLI and MCP demonstrations in both agent views.
const skill = guides.get("skills/terma/SKILL.md")!;
function example(language: string) {
  const block = skill.tree.children.find(node => node.type === "code" && node.lang === language);
  if (block?.type !== "code") throw new Error(`Agent skill needs a ${language} example`);
  return block.value;
}
await writeFile(resolve(site, "src/agents/examples.json"), JSON.stringify({ cli: example("bash"), mcp: example("text") }));

async function rewriteUrl(url: string, guide: Guide, image: boolean): Promise<string> {
  let target = url;
  // Absolute links to this source tree must resolve like relative source links.
  const sourcePrefix = `${github}/`;
  if (target.startsWith(sourcePrefix)) {
    const match = target.slice(sourcePrefix.length).match(/^(?:blob|tree)\/main\/(.*)$/);
    if (!match) return url;
    target = `/${match[1]}`;
  } else if (target.startsWith(`${rawGithub}/`)) {
    target = `/${target.slice(rawGithub.length + 1)}`;
  } else if (/^(?:[a-z][a-z\d+.-]*:|\/\/)/i.test(target)) {
    return url;
  }

  const match = target.match(/^([^?#]*)(\?[^#]*)?(#.*)?$/);
  if (!match) throw new Error(`Cannot resolve ${url} in ${guide.source}`);
  const path = decodeURIComponent(match[1] ?? "");
  const query = match[2] ?? "";
  const hash = match[3] ?? "";
  const anchor = decodeURIComponent(hash.slice(1));
  const absolute = !path
    ? resolve(repository, guide.source)
    : path.startsWith("/")
      ? resolve(repository, `.${path}`)
      : resolve(dirname(resolve(repository, guide.source)), path);
  const source = relative(repository, absolute).split(sep).join("/");
  if (source.startsWith("../") || source === "..") {
    throw new Error(`Link leaves the repository: ${url} in ${guide.source}`);
  }

  const publicFile = publicFiles[source];
  if (publicFile) return `${publicFile}${query}${hash}`;
  const local = guides.get(source);
  if (local) {
    if (anchor && !local.headings.has(anchor)) {
      throw new Error(`Unknown heading #${anchor} in ${source} (linked from ${guide.source})`);
    }
    return `/docs/${local.slug}/${query}${hash}`;
  }
  if (source === "docs" || source === "docs/README.md") return `/docs/${query}${hash}`;
  if (source === "README.md" && readmePages[anchor]) return `${readmePages[anchor]}${query}`;

  const info = await stat(absolute);
  const encoded = source.split("/").map(encodeURIComponent).join("/");
  // Images need bytes, not GitHub's HTML source viewer.
  const base = image ? rawGithub : `${github}/${info.isDirectory() ? "tree" : "blob"}/main`;
  return `${base}/${encoded}${query}${hash}`;
}

function escapeMdx(source: string): string {
  const edits: { start: number; end: number; value: string }[] = [];
  const tree = markdown.parse(source);
  walk(tree, (node) => {
    // Code nodes remain untouched, including all examples and inline type names.
    if ((node.type !== "text" && node.type !== "html") || !node.position) return;
    const start = node.position.start.offset;
    const end = node.position.end.offset;
    if (start === undefined || end === undefined) return;
    const value = source.slice(start, end).replace(/(\\*)([<{}])/g, (whole, slashes: string, char: string) => {
      if (slashes.length % 2) return whole;
      const entity = char === "<" ? "&lt;" : char === "{" ? "&#123;" : "&#125;";
      return `${slashes}${entity}`;
    });
    if (value !== source.slice(start, end)) edits.push({ start, end, value });
  });
  for (const edit of edits.sort((a, b) => b.start - a.start)) {
    source = source.slice(0, edit.start) + edit.value + source.slice(edit.end);
  }
  return source;
}

await mkdir(destination, { recursive: true });
for (const guide of guides.values()) {
  const links: Promise<void>[] = [];
  walk(guide.tree, (node) => {
    if (node.type === "link" || node.type === "image" || node.type === "definition") {
      links.push(rewriteUrl(node.url, guide, node.type === "image").then((url) => { node.url = url; }));
    }
  });
  await Promise.all(links);
  const heading = guide.tree.children.find((node) => node.type === "heading");
  const title = heading ? text(heading) : guide.slug;
  const description = descriptions[guide.slug];
  const frontmatter = `---\ntitle: ${JSON.stringify(title)}\ndescription: ${JSON.stringify(description)}\n---\n\n`;
  const output = frontmatter + escapeMdx(markdown.stringify(guide.tree));
  await writeFile(resolve(destination, `${guide.slug}.md`), output);
}
console.log(`Generated ${guides.size} documentation routes from repository sources.`);
