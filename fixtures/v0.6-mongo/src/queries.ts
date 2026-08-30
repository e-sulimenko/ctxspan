import mongoose, { Schema, model } from "mongoose";

const userSchema = new Schema({ email: String }, { collection: "users" });
export const User = mongoose.model("User", userSchema);

const orderSchema = new Schema({ sku: String }, { collection: "orders" });
export const Order = model("Order", orderSchema);

export function findUserNative(db: {
  collection: (name: string) => { findOne: (filter: object) => unknown };
}) {
  return db.collection("users").findOne({});
}

export function listUsers() {
  return User.find();
}

export function createOrder() {
  return Order.insertOne({ sku: "x" });
}

export function skipIdentCollection(
  db: { collection: (name: string) => unknown },
  name: string,
) {
  return db.collection(name);
}

export function skipModelIdent(name: string, schema: object) {
  return mongoose.model(name, schema);
}

export function skipInterp(
  db: { collection: (name: string) => unknown },
  suffix: string,
) {
  return db.collection(`users_${suffix}`);
}
