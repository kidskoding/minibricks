# Demo

Every pull request gets a demo of its web UI, so it can be checked in a browser before it merges. The [demo workflow](../.github/workflows/demo.yml) posts the link on the pull request, and pushes to master update the main one.

The SQL engine doesn't run on Cloudflare, so the demo plays back answers a real server gave:

1. `seed.sh` fills a warehouse with the sample tables in `data/` and a few jobs, one of them failing on purpose.
2. `build.mjs` asks a running server for the UI's files and for its answers to the requests the UI makes, and saves them as `site/` and `fixtures.json`. It also adds `demo.css`, which puts a "Demo · sample data" strip along the bottom of the page so nobody takes it for a real server, and a `minibricks-demo` meta tag, which swaps the token box for an Enter demo button.
3. `worker.js` serves `site/` and answers the API from `fixtures.json`. Any token signs in, queries outside the recording get an error that says so, and changes to jobs are turned off.

If the UI starts sending a query the recording doesn't have, add it to `build.mjs`. The table tree's query there has to match the UI's.

To try it locally, run `minibricks serve` on a seeded warehouse, then:

```sh
node demo/build.mjs http://127.0.0.1:8080 <token>
cd demo && npx wrangler dev
```

The workflow needs `CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID` in the repo's Actions secrets.
