import { gql } from '@apollo/client';

export const ProjectsDocument = gql`
  query DataLabProjects {
    result: project {
      id
    }
  }
`;
