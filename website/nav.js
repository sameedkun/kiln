// The sidebar, in order. A page is a Markdown file in docs/guides, named here without its .md.
// To add a guide: write it there, and add one line here: its file and a short name.
// A guide without a line still gets a page, under "More", and the build says so.
export default [
  {
    title: "Start",
    pages: [
      ["introduction", "What Kiln is"],
      ["requirements", "What you need"],
      ["installing", "Install and update"],
      ["first-run", "First run"],
    ],
  },
  {
    title: "Your projects",
    pages: [
      ["sites", "Sites and domains"],
      ["https-and-names", "HTTPS and names"],
      ["php", "PHP"],
      ["node", "Node"],
      ["other-languages", "Go, Rust and Python"],
      ["dev-processes", "Workers, Vite and Stripe"],
    ],
  },
  {
    title: "Data",
    pages: [
      ["services", "Databases and services"],
      ["snapshots", "Snapshots and dumps"],
      ["your-own-service", "A service of your own"],
    ],
  },
  {
    title: "Moving to Kiln",
    pages: [
      ["moving-to-kiln", "From another tool"],
      ["moving-from-herd", "Move from Herd"],
      ["moving-databases", "Move your databases"],
    ],
  },
  {
    title: "Working with Kiln",
    pages: [
      ["parallel-work", "Two branches at once"],
      ["ai-assistants", "AI assistants"],
      ["sharing", "Share a site"],
      ["debugging", "See what a site does"],
      ["queries", "Find slow queries"],
    ],
  },
  {
    title: "Help",
    pages: [
      ["troubleshooting", "Doctor and troubleshooting"],
      ["questions", "Questions people ask"],
      ["privacy-and-safety", "Privacy and safety"],
      ["uninstalling", "Uninstall"],
    ],
  },
  {
    title: "Reference",
    pages: [
      ["kiln-toml", "kiln.toml"],
      ["commands", "Commands"],
      ["../../CONTRIBUTING", "Contributing"],
    ],
  },
];
