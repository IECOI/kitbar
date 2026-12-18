import http from "node:http";

const target = process.argv[2] || "1.1.0";
const port = Number(process.env.MOCK_REGISTRY_PORT || 19876);

const req = http.request(
  `http://127.0.0.1:${port}/_admin/gateway-version?version=${encodeURIComponent(target)}`,
  { method: "POST" },
  (res) => {
    let body = "";
    res.on("data", (c) => {
      body += c;
    });
    res.on("end", () => {
      console.log(body);
      process.exit(res.statusCode === 200 ? 0 : 1);
    });
  },
);
req.on("error", (err) => {
  console.error("无法连接 mock-registry:", err.message);
  process.exit(1);
});
req.end();
