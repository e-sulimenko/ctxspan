const axios = require('axios');

async function callUsers() {
  await fetch('/api/users', { method: 'POST' });
}

async function health() {
  await axios.get('/health');
}

async function other() {
  await fetch('http://other.internal/users');
}

module.exports = { callUsers, health, other };
