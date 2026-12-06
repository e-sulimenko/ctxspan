const {Job} = require('../types/Job');
const {queryMixin} = require('../../helpers/crudSchemaMixins');

module.exports = {
  ...queryMixin({
    commonResolve(parent, args, context) {
      return context;
    },
    type: Job,
    pickedQueries: ['list', 'get'],
  }),
};
