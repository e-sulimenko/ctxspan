const {Job} = require('../types/Job');
const {mutationsMixin} = require('../../helpers/crudSchemaMixins');

module.exports = {
  ...mutationsMixin({
    commonResolve(parent, args, context) {
      return context;
    },
    type: Job,
    pickedMutations: ['create', 'remove'],
  }),
};
