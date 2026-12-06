const {GraphQLSchema, GraphQLObjectType} = require('graphql');

module.exports = new GraphQLSchema({
  query: new GraphQLObjectType({
    name: 'Query',
    fields: {
      ...require('./queries/account'),
      ...require('./queries/explicit'),
      ...require('./queries/unknown'),
      ...require('./queries/spread'),
      ...require('./queries/alias'),
      ...require('./queries/scope'),
      ...require('./queries/broken'),
    },
  }),
  mutation: new GraphQLObjectType({
    name: 'Mutation',
    fields: {
      ...require('./mutations/audience'),
      ...require('./mutations/loose'),
    },
  }),
});
