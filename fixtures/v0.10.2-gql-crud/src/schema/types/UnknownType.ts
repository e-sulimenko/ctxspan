import CustomGraphQLObjectType from '../../helpers/CustomGraphQLObjectType';
import UnknownService from '../../services/UnknownService';

export const UnknownType = new CustomGraphQLObjectType({
  name: 'Unknown',
  fields: {},
  service: UnknownService,
});
