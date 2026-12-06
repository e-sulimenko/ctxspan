import { GraphQLObjectType } from 'graphql';

export default class CustomGraphQLObjectType extends GraphQLObjectType {
  constructor(config: GraphQLObjectTypeConfig) {
    super({...config, name: config.name});
  }
}
