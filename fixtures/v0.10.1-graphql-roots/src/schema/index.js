const {GraphQLSchema, GraphQLObjectType} = require('graphql');

module.exports = new GraphQLSchema({
  query: new GraphQLObjectType({
    name: 'Query',
    fields: {
      ...require('./queries/account'),
      ...require('./queries/vcs').default,
      ...require('./queries/user'),
      ...require('./queries/order'),
      ...require('./queries/broken'),
      ...require('./queries/dict'),
    },
  }),
  mutation: new GraphQLObjectType({
    name: 'Mutation',
    fields: {
      ...require('./mutations/audienceQuery'),
    },
  }),
  subscription: new GraphQLObjectType({
    name: 'Subscription',
    fields: {
      ...require('./subscriptions').default,
    },
  }),
});
