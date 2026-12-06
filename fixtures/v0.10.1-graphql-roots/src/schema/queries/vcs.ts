import { queryMixin } from '../../helpers/crudSchemaMixins';
import CustomGraphQLObjectType from '../../helpers/CustomGraphQLObjectType';

const commonResolve = (parent: unknown, args: unknown, context: unknown) => context;

export default queryMixin({
  type: new CustomGraphQLObjectType({
    name: 'vcs',
    fields: {},
  }),
  commonResolve,
  extensions: {
    getRepositories: {
      resolve() {
        return [];
      },
    },
    getBranches: {
      resolve() {
        return [];
      },
    },
  },
});
