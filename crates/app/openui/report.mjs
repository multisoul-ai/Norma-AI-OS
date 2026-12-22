import * as z from "zod/v4";

// Load before OpenUI creates schemas. WKWebView's CSP blocks dynamic compilation.
z.config({ jitless: true });

export const statuses = {
  report: ["passed", "failed", "uncovered"],
  comparison: ["preferred", "alternative", "deferred"],
  progress: ["done", "active", "pending"],
};

// Match Rust chars().count() and the text rules in staff/openui/segments.rs.
const text = (max, multiline = false) => z.string().refine(value => {
  const singleLine = multiline ? value.replace(/[\r\n\t]/g, "") : value;
  return (multiline || value.trim()) && [...value].length <= max && !/\p{Cc}/u.test(singleLine);
});
const schema = z.discriminatedUnion("kind", Object.entries(statuses).map(([kind, allowed]) =>
  z.strictObject({
    kind: z.literal(kind),
    title: text(96),
    rows: z.array(z.strictObject({
      label: text(120),
      detail: text(600, true),
      status: z.enum(allowed),
    })).max(40),
  }),
));

export function readPanel(raw) {
  try {
    return schema.safeParse(JSON.parse(raw)).data;
  } catch {
    return undefined;
  }
}
