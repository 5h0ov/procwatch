//! Well-known tools, named by a piece of their command line: a readable name beats the script
//! file. To add one, add a row to the right group.
//!
//! Pieces are lowercase with backslashes. First match wins, so specific rows sit above general
//! ones. npm packages are matched inside `node_modules\` so a project folder with the same name
//! (D:\projects\convex) isn't mistaken for the tool.

/// Editors' language servers and helpers.
const EDITORS: &[(&str, &str)] = &[
    ("eslint\\server\\out\\eslintserver", "ESLint server"),
    ("vscode-eslint", "ESLint server"),
    ("prettier-vscode", "Prettier"),
    ("node_modules\\biome", "Biome"),
    ("vscode-json-languageserver", "JSON language server"),
    ("jsonservermain", "JSON language server"),
    ("cssservermain", "CSS language server"),
    ("htmlservermain", "HTML language server"),
    ("markdown-language-features", "Markdown language server"),
    ("github.copilot", "GitHub Copilot"),
    ("copilot-language-server", "GitHub Copilot"),
    ("astro-language-server", "Astro language server"),
    ("svelte-language-server", "Svelte language server"),
    ("vue-language-server", "Vue language server"),
    ("@vue\\language-server", "Vue language server"),
    ("yaml-language-server", "YAML language server"),
    ("bash-language-server", "Bash language server"),
    ("intelephense", "PHP language server"),
    ("typescript-language-server", "TypeScript server"),
];

/// Dev servers, bundlers and platform CLIs.
const WEB: &[(&str, &str)] = &[
    ("next\\dist\\server\\lib\\start-server", "Next.js server"),
    ("next\\dist\\compiled\\jest-worker", "Next.js worker"),
    ("next\\dist\\bin\\next\" dev", "Next.js dev"),
    ("next\\dist\\bin\\next dev", "Next.js dev"),
    ("next\\dist\\bin\\next\" build", "Next.js build"),
    ("next\\dist\\bin\\next build", "Next.js build"),
    ("next\\dist\\bin\\next\" start", "Next.js server"),
    ("next\\dist\\bin\\next start", "Next.js server"),
    ("vite\\bin\\vite.js build", "Vite build"),
    ("vite\\bin\\vite.js preview", "Vite preview"),
    ("vite\\bin\\vite.js", "Vite dev server"),
    ("astro\\astro.js", "Astro"),
    ("@sveltejs\\kit", "SvelteKit"),
    ("node_modules\\nuxt", "Nuxt"),
    ("@remix-run", "Remix"),
    ("@angular\\cli", "Angular CLI"),
    ("node_modules\\react-scripts", "Create React App"),
    ("webpack-dev-server", "webpack dev server"),
    ("webpack\\bin", "webpack"),
    ("@esbuild", "esbuild"),
    ("esbuild.exe", "esbuild"),
    ("turbo\\bin", "Turborepo"),
    ("node_modules\\nodemon", "nodemon (restarts on change)"),
    ("tsx\\dist\\cli", "tsx"),
    ("node_modules\\ts-node", "ts-node"),
    ("typescript\\bin\\tsc", "TypeScript compiler"),
    ("typescript\\lib\\tsc.js", "TypeScript compiler"),
    ("tailwindcss\\lib\\cli", "Tailwind CSS"),
    ("@tailwindcss\\cli", "Tailwind CSS"),
    ("node_modules\\storybook", "Storybook"),
    ("expo\\bin\\cli", "Expo"),
    ("node_modules\\react-native", "React Native"),
    ("node_modules\\wrangler", "Cloudflare Wrangler"),
    ("node_modules\\vercel", "Vercel CLI"),
    ("node_modules\\netlify-cli", "Netlify CLI"),
    ("node_modules\\firebase-tools", "Firebase CLI"),
    ("node_modules\\prisma", "Prisma"),
    ("node_modules\\drizzle-kit", "Drizzle Kit"),
    ("node_modules\\convex", "Convex"),
    ("@electron\\get", "Electron"),
];

/// Test runners.
const TESTS: &[(&str, &str)] = &[
    ("node_modules\\vitest", "Vitest"),
    ("jest-worker", "Jest worker"),
    ("jest\\bin", "Jest"),
    ("node_modules\\@playwright", "Playwright"),
    ("node_modules\\playwright", "Playwright"),
    ("node_modules\\cypress", "Cypress"),
    ("node_modules\\mocha", "Mocha"),
];

/// Package managers, and MCP servers (AI assistants' tools, usually started through npx).
const PACKAGES: &[(&str, &str)] = &[
    ("pnpm\\bin\\pnpm.cjs", "pnpm"),
    ("npm-cli.js", "npm"),
    ("npx-cli.js", "npx"),
    ("yarn.js", "Yarn"),
    ("node_modules\\corepack", "Corepack"),
    ("@modelcontextprotocol\\server-", "MCP server"),
    ("mcp-server", "MCP server"),
    ("-mcp\\", "MCP server"),
];

/// Python.
const PYTHON: &[(&str, &str)] = &[
    ("uvicorn", "Uvicorn (Python web server)"),
    ("gunicorn", "Gunicorn (Python web server)"),
    ("manage.py runserver", "Django dev server"),
    ("flask run", "Flask dev server"),
    ("-m flask", "Flask dev server"),
    ("streamlit", "Streamlit"),
    ("jupyter-lab", "JupyterLab"),
    ("jupyter-notebook", "Jupyter Notebook"),
    ("ipykernel_launcher", "Jupyter kernel"),
    ("ipykernel", "Jupyter kernel"),
    ("celery", "Celery worker"),
    ("pytest", "pytest"),
    ("-m pip", "pip"),
    ("pip install", "pip"),
    ("ms-python.python", "Python extension"),
    ("debugpy", "Python debugger"),
    ("ruff", "Ruff"),
    ("mypy", "mypy"),
];

/// Java, Ruby, PHP, Go and .NET.
const OTHERS: &[(&str, &str)] = &[
    ("org.gradle.launcher.daemon", "Gradle daemon"),
    ("gradle", "Gradle"),
    ("org.codehaus.plexus.classworlds", "Maven"),
    ("jdt.ls", "Java language server"),
    ("kotlin-language-server", "Kotlin language server"),
    ("sonarlint", "SonarLint"),
    ("rails server", "Rails server"),
    ("artisan serve", "Laravel dev server"),
    ("hugo server", "Hugo dev server"),
    ("dotnet watch", ".NET watch"),
    ("vbcscompiler", ".NET compiler server"),
    ("msbuild.dll", "MSBuild"),
];

const GROUPS: &[&[(&str, &str)]] = &[EDITORS, WEB, TESTS, PACKAGES, PYTHON, OTHERS];

pub fn label(c: &str) -> Option<String> {
    if c.is_empty() {
        return None;
    }
    let c = c.to_ascii_lowercase().replace('/', "\\");
    // Skip the program's own path: "C:\…\nodejs\node.exe" would otherwise match words like "node".
    let args = match c.strip_prefix('"') {
        Some(rest) => rest.split_once('"').map_or("", |(_, a)| a),
        None => c.split_once(' ').map_or("", |(_, a)| a),
    };
    GROUPS.iter().flat_map(|g| g.iter()).find(|(k, _)| args.contains(k)).map(|&(_, l)| l.to_string())
}
