export async function postUser(user: { name: string }) {
  await fetch('/api/users', { method: 'POST', body: JSON.stringify(user) });
}

export async function ping() {
  await fetch('http://other.internal/users');
}
