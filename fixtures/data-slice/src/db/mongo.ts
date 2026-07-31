export function findUser(db: { collection: (name: string) => { findOne: (filter: object) => unknown } }) {
  return db.collection('users').findOne({});
}
