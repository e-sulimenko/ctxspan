const express = require('express');
const { publishUser } = require('./publish');

// Provider package declared by the consumer repo in the workspace yaml. The
// import proves that this repo depends on it (package link).
require('@acme/worker');

function createUser(req, res) {
  publishUser(req.body);
  res.json({ ok: true });
}

const app = express();
app.post('/api/users', createUser);

module.exports = { app };
