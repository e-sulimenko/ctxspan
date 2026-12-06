import CustomGraphQLObjectType from '../../helpers/CustomGraphQLObjectType';
import JobService from '../../services/JobService';

export const Job = new CustomGraphQLObjectType({
  name: 'Job',
  fields: {},
  service: JobService,
});
