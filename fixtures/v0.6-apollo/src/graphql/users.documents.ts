import { gql } from "@apollo/client";

export const UsersDocument = gql`
  query Users {
    users {
      id
    }
  }
`;
