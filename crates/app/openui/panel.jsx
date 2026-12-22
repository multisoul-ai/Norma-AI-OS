import { readPanel, statuses } from "./report.mjs";
import { createContext, useContext } from "react";
import { flushSync } from "react-dom";
import { createRoot } from "react-dom/client";
import { createLibrary, createStreamingParser, defineComponent, Renderer, useRenderNode } from "@openuidev/react-lang";
import * as z from "zod/v4";

const PanelContext = createContext(null);
const labels = document.documentElement.lang.startsWith("zh") ? PANEL_COPY.zh : PANEL_COPY.en;
const empty = { report: labels.empty, comparison: labels.empty_comparison, progress: labels.empty_progress };

const check = "m5 8 2 2 4-4";
const icons = {
  passed: check, failed: "m6 6 4 4m0-4-4 4", uncovered: "M5.5 8h5",
  preferred: check, alternative: "M5 8h6m-2.5-2.5L11 8l-2.5 2.5", deferred: "M6.5 6v4m3-4v4",
  done: check, active: "M8 4.5V8l2.5 1.5", pending: undefined,
};

function Status({ status }) {
  return <span className={`status ${status}`}>
    <svg aria-hidden="true" viewBox="0 0 16 16" fill="none" stroke="currentColor"
      strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
      <circle cx="8" cy="8" r="6.5" />
      {icons[status] && <path d={icons[status]} />}
    </svg>
    {labels[status]}
  </span>;
}

const Heading = defineComponent({
  name: "Heading",
  props: z.object({}),
  component() {
    const { title } = useContext(PanelContext);
    return <header className="title">
      <h1>{title}</h1>
      <span className="demo">{labels.demo}</span>
    </header>;
  },
});

const Counts = defineComponent({
  name: "Counts",
  props: z.object({}),
  component() {
    const { rows } = useContext(PanelContext);
    if (!rows.length) return null;
    return <dl>
      {statuses.report.map(status => <div key={status}>
        <dt><Status status={status} /></dt>
        <dd>{rows.filter(row => row.status === status).length}</dd>
      </div>)}
    </dl>;
  },
});

const Completion = defineComponent({
  name: "Completion",
  props: z.object({}),
  component() {
    const { rows } = useContext(PanelContext);
    if (!rows.length) return null;
    const done = rows.filter(row => row.status === "done").length;
    return <section className="completion">
      <div><span>{labels.done}</span><strong>{done} / {rows.length}</strong></div>
      <progress aria-label={labels.progress} value={done} max={rows.length} />
    </section>;
  },
});

const Rows = defineComponent({
  name: "Rows",
  props: z.object({}),
  component() {
    const { kind, rows } = useContext(PanelContext);
    if (!rows.length) return <p className="empty">{empty[kind]}</p>;
    return <ul role="list" className={kind}>
      {rows.map(({ label, detail, status }, i) =>
        <li key={i}>
          <div>
            <h2>{label}</h2>
            {detail && <p>{detail}</p>}
          </div>
          <Status status={status} />
        </li>)}
    </ul>;
  },
});

const Panel = defineComponent({
  name: "Panel",
  props: z.object({ children: z.array(z.union([Heading.ref, Counts.ref, Completion.ref, Rows.ref])) }),
  component: ({ props, renderNode }) => <main>{renderNode(props.children)}</main>,
});

const library = createLibrary({ components: [Panel, Heading, Counts, Completion, Rows], root: "Panel" });
// Only these fixed programs reach the parser. Host data remains React text.
const programs = {
  report: "root = Panel([Heading(), Counts(), Rows()])",
  comparison: "root = Panel([Heading(), Rows()])",
  progress: "root = Panel([Heading(), Completion(), Rows()])",
};

// Render the static tree directly, skipping Renderer.Content's inline loading styles.
function StaticContent({ node }) {
  const renderNode = useRenderNode();
  return renderNode(node);
}

function mount(host) {
  const panel = readPanel(host.dataset.payload);
  if (!panel) return;
  const parser = createStreamingParser(library.toJSONSchema(), library.root);
  const parsed = parser.set(programs[panel.kind], true);
  if (!parsed?.root || parsed.meta.errors.length) return;

  // Keep the native summary in place until the full panel has rendered.
  const container = document.createElement("div");
  const root = createRoot(container);
  flushSync(() => root.render(
    <PanelContext.Provider value={panel}>
      <Renderer.Root library={library} response={null} publishObservability={false}>
        <StaticContent node={parsed.root} />
      </Renderer.Root>
    </PanelContext.Provider>,
  ));
  if (container.querySelector("main h1") && container.querySelector("main ul, main .empty")) {
    host.replaceChildren(container);
  } else {
    root.unmount();
  }
}

const host = document.getElementById("root");
if (host) mount(host);
