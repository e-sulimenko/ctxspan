const {GraphQLSchema, GraphQLObjectType} = require('graphql');

module.exports = new GraphQLSchema({
  query: new GraphQLObjectType({
    name: 'Query',
    fields: {
      ...require('./queries/job'),
      ...require('./queries/jobArchive'),
      ...require('./queries/order'),
      ...require('./queries/unknown'),
    },
  }),
  mutation: new GraphQLObjectType({
    name: 'Mutation',
    fields: {
      ...require('./mutations/job'),
    },
  }),
});
