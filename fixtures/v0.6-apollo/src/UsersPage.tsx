import { useQuery } from "@apollo/client";
import { UsersDocument } from "./graphql/users.documents";

export function UsersPage() {
  useQuery(UsersDocument);
  return <div />;
}
