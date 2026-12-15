// Answers the web UI's API calls with what a real minibricks server said
// when build.mjs recorded it. Every other path is the UI's static files.

import fixtures from "./fixtures.json";

const normalize = (sql) => sql.replace(/\s+/g, " ").trim().replace(/;$/, "");

const json = (body, status = 200) => Response.json(body, { status });
const refuse = (status, error) => json({ error }, status);

export default {
  async fetch(request) {
    const url = new URL(request.url);
    if (url.pathname === "/api/health") {
      return new Response("ok");
    }
    // Any token signs in, since there's nothing private here.
    if (!/^Bearer \S+/.test(request.headers.get("authorization") ?? "")) {
      return refuse(401, "send a token in an `Authorization: Bearer` header");
    }

    if (request.method === "POST" && url.pathname === "/api/sql") {
      const { query = "" } = await request.json().catch(() => ({}));
      const answer = fixtures.sql[normalize(query)];
      if (answer) {
        return json(answer);
      }
      return refuse(
        400,
        "This preview runs on recorded sample data, so it can only answer the queries the UI " +
          "makes on its own and these examples:\n\n" +
          fixtures.examples.join(";\n\n") +
          "\n\nRun minibricks yourself to query anything.",
      );
    }

    if (request.method === "GET") {
      const answer = fixtures.get[url.pathname + url.search];
      return answer ? json(answer) : refuse(404, "the preview has nothing recorded here");
    }

    return refuse(403, "The preview is read-only. Run minibricks yourself to add or change jobs.");
  },
};
